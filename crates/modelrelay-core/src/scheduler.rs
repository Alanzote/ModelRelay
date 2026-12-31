//! Simulation and operator qualification share FIFO, never mutation methods.
use crate::control::{BlockReason, CancelMode, Phase};
use crate::recovery::{Journal, Stage};
use crate::{Applied, Error, Result, Supervisor, ipc::Session};
use modelrelay_plugin_sdk::{
    EmptyParams,
    backend::{
        BeginReply, EndpointParams, LoadParams, OperatorBeginParams, QualifyBeginParams,
        ResidentSpec, UnloadParams, WaitIdleParams, WaitIdleReply,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{Arc, Mutex, RwLock, atomic::Ordering},
    time::Instant,
};
use tokio::sync::{Notify, Semaphore};

pub(crate) struct Approval {
    pub digest: String,
    pub limits: Option<Limits>,
    pub desktop_close: bool,
    pub _endpoint_guard: crate::platform::EndpointGuard,
}
pub(crate) struct Limits {
    pub max_requests: u64,
    pub seconds: u64,
    pub expires: Instant,
}

#[derive(Default, Serialize)]
pub(crate) struct Metrics {
    pub pre_admission_rejections: BTreeMap<&'static str, u64>,
    pub startup_stage: Option<Stage>,
    pub startup_resident: bool,
    pub active: usize,
    pub peak_active: usize,
    pub reserved_kv_tokens: u64,
    pub active_prompt_processing: usize,
    pub active_generating: usize,
    pub active_draining: usize,
    pub active_cancelling: usize,
    #[serde(skip)]
    coord: Coordinator,
    pub queued: usize,
    pub blocked: bool,
    pub blocked_reason: Option<BlockReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_detail: Option<String>,
    pub draining: bool,
    #[serde(skip)]
    pub drain_failed: bool,
    pub admitted: u64,
    pub startup: u64,
    pub transitions: u64,
    pub short_residency_switches: u64,
    #[serde(skip)]
    pub resident_requests: u64,
    pub reloads: u64,
    pub reused: u64,
    pub attempts: u64,
    pub completed: u64,
    pub canceled_waiters: u64,
    pub canceled_active: u64,
    pub aborted_active: u64,
    pub blocked_waiters: u64,
    pub overflow: u64,
    pub last_loaded_profile: Option<String>,
    pub active_profile: Option<String>,
    pub phase: Phase,
    pub load_progress: Option<u8>,
    pub phase_chunks: u64,
    #[serde(skip)]
    pub phase_since: Option<Instant>,
    pub failed: u64,
    pub queue_us: u128,
    pub prepare_us: u128,
    pub verified_load_us: u128,
    pub verified_unload_us: u128,
    pub response_us: u128,
}

impl Metrics {
    fn verified_load(&mut self, profile: &str) {
        match self.last_loaded_profile.as_deref() {
            None => self.startup += 1,
            Some(previous) if previous == profile => self.reloads += 1,
            Some(_) => self.transitions += 1,
        }
        self.last_loaded_profile = Some(profile.to_owned());
        self.resident_requests = 1;
    }
    pub(crate) fn set_phase(&mut self, phase: Phase, profile: Option<&str>) {
        self.phase = phase;
        if let Some(p) = profile {
            self.active_profile = Some(p.to_owned());
        } else if phase == Phase::Idle {
            self.active_profile = None;
        }
        self.load_progress = if phase == Phase::Loading {
            Some(0)
        } else {
            None
        };
        self.phase_chunks = 0;
        self.phase_since = if phase == Phase::Idle {
            None
        } else {
            Some(Instant::now())
        };
    }
    pub(crate) fn phase_elapsed_ms(&self) -> u64 {
        self.phase_since
            .map_or(0, |t| t.elapsed().as_millis().min(u64::MAX as u128) as u64)
    }
}

#[derive(Serialize)]
pub struct RouteCapacityReport {
    pub profile: String,
    pub context: u32,
    pub max_parallel: u32,
    pub unified_kv_cache: bool,
    pub switch_grace_ms: u64,
    pub output_cap: u32,
}

#[derive(Serialize)]
pub struct CapacityReport<'a> {
    pub max_resident_profiles: u32,
    pub resident_profile: Option<&'a str>,
    pub active: usize,
    pub peak_active: usize,
    pub queued: usize,
    pub reserved_kv_tokens: u64,
    pub routes: BTreeMap<String, RouteCapacityReport>,
    pub active_prompt_processing: usize,
    pub active_generating: usize,
    pub active_draining: usize,
    pub active_cancelling: usize,
}

#[derive(Serialize)]
pub struct HttpStatusPayload<'a> {
    pub version: &'static str,
    #[serde(flatten)]
    pub metrics: &'a Metrics,
    pub phase_elapsed_ms: u64,
    pub capacity: CapacityReport<'a>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    epoch: u64,
    idle: bool,
    resident: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Endpoint {
    endpoint: SocketAddr,
}

struct Backend {
    journal: Journal,
    session: Option<Session>,
    epoch: u64,
    owned: Value,
    next: u64,
    run: Option<String>,
    last_detail: Option<String>,
}

fn stage_label(stage: Stage) -> &'static str {
    match stage {
        Stage::Empty => "empty",
        Stage::Loading => "loading",
        Stage::Resident => "resident",
        Stage::Serving => "serving",
        Stage::Unloading => "unloading",
    }
}

fn startup_block_detail(stage: Stage, has_resident: bool) -> Option<String> {
    match (stage != Stage::Empty, has_resident) {
        (true, true) => Some(format!(
            "previous journal ended at {} and backend already has a resident model",
            stage_label(stage)
        )),
        (true, false) => Some(format!(
            "previous journal ended at {} instead of empty",
            stage_label(stage)
        )),
        (false, true) => Some("backend already had a resident model at startup".into()),
        (false, false) => None,
    }
}

impl Backend {
    fn set_detail(&mut self, msg: impl Into<String>) {
        self.last_detail = crate::ipc::sanitize_detail(&msg.into());
    }
    fn take_detail(&mut self) -> Option<String> {
        self.last_detail.take()
    }
    fn verify_with(&mut self, expected: &Value, prefix: Option<&str>) -> Result<()> {
        self.last_detail = None;
        let format_msg = |msg: String| match prefix {
            Some(p) => format!("{p}: {msg}"),
            None => msg,
        };
        let Some(session) = self.session.as_mut() else {
            self.set_detail(format_msg("backend session disconnected".into()));
            return Err(Error::Disconnected);
        };
        let s: Snapshot = match session.call("snapshot", EmptyParams {}) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                let raw = if error == Error::Rejected {
                    session
                        .take_detail()
                        .unwrap_or_else(|| "backend rejected verification".into())
                } else {
                    format!("backend IPC error ({error:?})")
                };
                self.set_detail(format_msg(raw));
                return Err(error);
            }
        };
        if !s.idle {
            self.set_detail(format_msg("backend reported busy (not idle)".into()));
            return Err(Error::Unverified);
        }
        if s.epoch != self.epoch {
            self.set_detail(format_msg("backend session epoch changed".into()));
            return Err(Error::Unverified);
        }
        if s.resident != *expected {
            let why = if expected.is_null() {
                "resident still loaded when empty expected"
            } else if s.resident.is_null() {
                "expected resident disappeared"
            } else {
                "resident profile or configuration mismatch"
            };
            self.set_detail(format_msg(why.into()));
            return Err(Error::Unverified);
        }
        Ok(())
    }
    fn inspect(&mut self) -> Result<()> {
        self.verify_with(&self.owned.clone(), None)
    }
    fn wait_idle(&mut self, stage: AbortStage) -> Result<WaitIdleReply> {
        self.last_detail = None;
        let Some(session) = self.session.as_mut() else {
            self.set_detail("cancel settle: backend session disconnected");
            return Err(Error::Disconnected);
        };
        let expected = self.owned.clone();
        let instance = expected["instance"].as_str().unwrap_or_default().to_owned();
        let (timeout_ms, min_idle_checks, dwell_ms) = stage.policy();
        let method = if self.run.is_some() {
            "qualify_wait_idle"
        } else {
            "wait_idle"
        };
        let ipc_limit = std::time::Duration::from_millis(timeout_ms)
            .min(std::time::Duration::from_secs(120))
            + std::time::Duration::from_secs(10);
        let reply: WaitIdleReply = match session.call_with_limit(
            method,
            WaitIdleParams {
                epoch: self.epoch,
                instance,
                timeout_ms,
                min_idle_checks,
                dwell_ms,
            },
            ipc_limit,
        ) {
            Ok(reply) => reply,
            Err(error) => {
                let raw = if error == Error::Rejected {
                    session
                        .take_detail()
                        .unwrap_or_else(|| "backend rejected cancel settle".into())
                } else {
                    format!("backend IPC error ({error:?})")
                };
                self.set_detail(format!("cancel settle: {raw}"));
                return Err(error);
            }
        };
        if !reply.idle {
            self.set_detail("cancel settle: backend reported busy (not idle)");
            return Err(Error::Unverified);
        }
        if reply.epoch != self.epoch {
            self.set_detail("cancel settle: backend session epoch changed");
            return Err(Error::Unverified);
        }
        let actual = serde_json::to_value(&reply.resident).map_err(|_| Error::Protocol)?;
        if actual != expected {
            let why = if actual.is_null() {
                "expected resident disappeared"
            } else {
                "resident profile or configuration mismatch"
            };
            self.set_detail(format!("cancel settle: {why}"));
            return Err(Error::Unverified);
        }
        Ok(reply)
    }
    fn change_with_progress(
        &mut self,
        action: &str,
        method: &str,
        params: impl Serialize,
        on_progress: impl FnMut(u8),
    ) -> Result<()> {
        self.last_detail = None;
        let Some(session) = self.session.as_mut() else {
            self.set_detail(format!("{action}: backend session disconnected"));
            return Err(Error::Disconnected);
        };
        let applied: Applied = match session.call_with_progress(method, params, on_progress) {
            Ok(applied) => applied,
            Err(error) => {
                let raw = if error == Error::Rejected {
                    session
                        .take_detail()
                        .unwrap_or_else(|| "backend rejected operation".into())
                } else {
                    format!("backend IPC error ({error:?})")
                };
                self.set_detail(format!("{action}: {raw}"));
                return Err(error);
            }
        };
        if !applied.applied {
            self.set_detail(format!("{action}: backend did not confirm operation"));
            return Err(Error::Unverified);
        }
        Ok(())
    }
    fn change(&mut self, action: &str, method: &str, params: impl Serialize) -> Result<()> {
        self.change_with_progress(action, method, params, |_| {})
    }
    fn unload(&mut self, stats: &Mutex<Metrics>) -> Result<u128> {
        if stats.lock().unwrap().blocked {
            self.set_detail("scheduler already blocked before unload");
            return Err(Error::Blocked);
        }
        let unloading_profile = self.owned["profile"].as_str().map(str::to_owned);
        stats
            .lock()
            .unwrap()
            .set_phase(Phase::Unloading, unloading_profile.as_deref());
        if let Err(e) = self.journal.record(Stage::Unloading) {
            self.set_detail("unload journal write failed");
            return Err(e);
        }
        if stats.lock().unwrap().blocked {
            self.set_detail("scheduler blocked during unload");
            return Err(Error::Blocked);
        }
        let started = Instant::now();
        let instance = self.owned["instance"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        self.change(
            "unload",
            if self.run.is_some() {
                "qualify_unload"
            } else {
                "sim_unload"
            },
            UnloadParams {
                epoch: self.epoch,
                instance,
            },
        )?;
        stats
            .lock()
            .unwrap()
            .set_phase(Phase::Verifying, unloading_profile.as_deref());
        self.verify_with(&Value::Null, Some("post-unload check"))?;
        if let Err(e) = self.journal.record(Stage::Empty) {
            self.set_detail("empty journal write failed");
            return Err(e);
        }
        self.owned = Value::Null;
        let elapsed = started.elapsed().as_micros();
        let mut m = stats.lock().unwrap();
        m.verified_unload_us += elapsed;
        m.coord.resident = None;
        Ok(elapsed)
    }
    fn prepare(
        &mut self,
        target: &Target,
        stats: &Mutex<Metrics>,
        info: &mut Admission,
    ) -> Result<String> {
        self.last_detail = None;
        stats
            .lock()
            .unwrap()
            .set_phase(Phase::Verifying, Some(&target.profile));
        self.verify_with(&self.owned.clone(), Some("pre-request check"))?;
        if self.owned["profile"] == target.profile {
            let mut m = stats.lock().unwrap();
            m.reused += 1;
            m.resident_requests += 1;
        } else {
            if !self.owned.is_null() {
                let short = {
                    let m = stats.lock().unwrap();
                    m.resident_requests <= 2
                };
                info.unload_us = self.unload(stats)?;
                if short {
                    stats.lock().unwrap().short_residency_switches += 1;
                }
            }
            self.next = self.next.checked_add(1).ok_or_else(|| {
                self.set_detail("instance counter exhausted");
                Error::Blocked
            })?;
            let intended_spec = ResidentSpec {
                profile: target.profile.clone(),
                model: target.model.clone(),
                context: target.context,
                settings: (*target.settings).clone(),
                instance: format!(
                    "{}-{}",
                    self.run.as_deref().unwrap_or("simulation"),
                    self.next
                ),
            };
            let intended = serde_json::to_value(&intended_spec).map_err(|_| Error::Protocol)?;
            if stats.lock().unwrap().blocked {
                self.set_detail("scheduler already blocked before load");
                return Err(Error::Blocked);
            }
            if let Err(e) = self.journal.record(Stage::Loading) {
                self.set_detail("load journal write failed");
                return Err(e);
            }
            if stats.lock().unwrap().blocked {
                self.set_detail("scheduler blocked during load");
                return Err(Error::Blocked);
            }
            stats
                .lock()
                .unwrap()
                .set_phase(Phase::Loading, Some(&target.profile));
            let started = Instant::now();
            self.change_with_progress(
                "load",
                if self.run.is_some() {
                    "qualify_load"
                } else {
                    "sim_load"
                },
                LoadParams {
                    epoch: self.epoch,
                    resident: intended_spec,
                },
                |pct| {
                    let mut m = stats.lock().unwrap();
                    if m.phase == Phase::Loading {
                        m.load_progress = Some(pct);
                    }
                },
            )?;
            stats
                .lock()
                .unwrap()
                .set_phase(Phase::Verifying, Some(&target.profile));
            self.verify_with(&intended, Some("post-load check"))?;
            if let Err(e) = self.journal.record(Stage::Resident) {
                self.set_detail("resident journal write failed");
                return Err(e);
            }
            self.owned = intended;
            let mut metrics = stats.lock().unwrap();
            info.load_us = started.elapsed().as_micros();
            metrics.verified_load_us += info.load_us;
            info.lifecycle = match metrics.last_loaded_profile.as_deref() {
                None => "startup",
                Some(p) if p == target.profile => "reload",
                _ => "transition",
            };
            metrics.coord.resident = Some(target.profile.clone());
            metrics.verified_load(&target.profile);
        }
        if stats.lock().unwrap().blocked {
            self.set_detail("scheduler blocked before serving");
            return Err(Error::Blocked);
        }
        if let Err(e) = self.journal.record(Stage::Serving) {
            self.set_detail("serving journal write failed");
            return Err(e);
        }
        self.owned["instance"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| {
                self.set_detail("prepared resident missing instance identifier");
                Error::Unverified
            })
    }
}

#[derive(Clone)]
pub(crate) struct Target {
    pub profile_index: usize,
    profile: String,
    model: String,
    pub context: u32,
    settings: Arc<Value>,
    pub cap: u32,
    max_parallel: u32,
    unified: bool,
    grace: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AbortStage {
    Streaming,
    BeforeHeaders,
}
impl AbortStage {
    pub(crate) fn policy(self) -> (u64, u32, u64) {
        match self {
            Self::Streaming => (15_000, 1, 0),
            Self::BeforeHeaders => (90_000, 2, 250),
        }
    }
    fn merge(self, other: Self) -> Self {
        if matches!(self, Self::BeforeHeaders) || matches!(other, Self::BeforeHeaders) {
            Self::BeforeHeaders
        } else {
            Self::Streaming
        }
    }
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Streaming => "abort_streaming",
            Self::BeforeHeaders => "abort_prefill",
        }
    }
}

pub(crate) struct ActiveRouting {
    pub active_preset: Option<String>,
    pub routes: BTreeMap<String, Target>,
}

pub(crate) struct Scheduler {
    pub routing: RwLock<ActiveRouting>,
    pub default_preset: Option<String>,
    default_routes: BTreeMap<String, Target>,
    pub presets: BTreeMap<String, BTreeMap<String, Target>>,
    pub diagnostics: crate::diagnostics::Recorder,
    pub endpoint: SocketAddr,
    pub approval: Option<Approval>,
    pub cancel_mode: CancelMode,
    pub stats: Mutex<Metrics>,
    pub body_slots: Semaphore,
    backend: Arc<Mutex<Backend>>,
    wake: Notify,
    pub closing: Arc<std::sync::atomic::AtomicBool>,
}
impl Scheduler {
    pub fn start(host: Supervisor, approval: Option<Approval>) -> Result<Arc<Self>> {
        Self::start_detailed(host, approval).map_err(|(err, _)| err)
    }

    pub fn start_detailed(
        mut host: Supervisor,
        approval: Option<Approval>,
    ) -> std::result::Result<Arc<Self>, (Error, Option<String>)> {
        let plain = |err| (err, None);
        if !host.plugin.manifest.capabilities.iter().any(|s| {
            s == if approval.is_some() {
                "lifecycle"
            } else {
                "simulation"
            }
        }) {
            return Err(plain(Error::Unsupported));
        }
        if host.cancel_mode == CancelMode::Abort
            && !host
                .plugin
                .manifest
                .capabilities
                .iter()
                .any(|s| s == "http_cancel")
        {
            return Err(plain(Error::Unsupported));
        }
        let cancel_mode = host.cancel_mode;
        let endpoint = host.config.backends[0].endpoint;
        if endpoint.ip() != std::net::Ipv4Addr::LOCALHOST {
            return Err(plain(Error::Endpoint));
        }
        // Aliases and presets may share large backend settings. Parse once per profile.
        let mut settings_by_profile = BTreeMap::<usize, Arc<Value>>::new();
        let mut resolve = |table: &[crate::Route]| {
            let mut routes = BTreeMap::new();
            for route in table {
                let (profile_index, p) = host
                    .config
                    .profiles
                    .iter()
                    .enumerate()
                    .find(|(_, p)| p.id == route.profile)
                    .ok_or_else(|| plain(Error::Config))?;
                let model = host
                    .config
                    .models
                    .iter()
                    .find(|m| m.id == p.model)
                    .ok_or_else(|| plain(Error::Config))?;
                let settings = match settings_by_profile.entry(profile_index) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.get().clone(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        let value: Value = serde_json::from_str(p.settings.get())
                            .map_err(|_| plain(Error::Config))?;
                        entry.insert(Arc::new(value)).clone()
                    }
                };
                routes.insert(
                    route.id.clone(),
                    Target {
                        profile_index,
                        profile: p.id.clone(),
                        model: model.key.clone(),
                        context: p.context,
                        settings,
                        cap: route.output_cap,
                        max_parallel: p.max_parallel,
                        unified: p.unified_kv_cache,
                        grace: p.switch_grace_ms,
                    },
                );
            }
            Ok(routes)
        };
        let default_routes = resolve(&host.config.routes)?;
        let default_preset = host.config.default_preset.clone();
        let mut presets = BTreeMap::new();
        for preset in &host.config.presets {
            presets.insert(preset.id.clone(), resolve(&preset.routes)?);
        }
        let receipt = approval.as_ref().map(|a| {
            let Some(limits) = &a.limits else {
                return format!(
                    "{} operator exclusive identifier-race experimental-idle cleanup",
                    a.digest
                );
            };
            format!(
                "{} {} {} exclusive identifier-race experimental-idle",
                a.digest, limits.max_requests, limits.seconds
            )
        });
        let journal = Journal::open(
            &host.root,
            &host.config.backends[0],
            receipt.as_deref(),
            approval.as_ref().is_some_and(|a| a.limits.is_none()),
        )
        .map_err(plain)?;
        host.connect_until(
            approval
                .as_ref()
                .and_then(|a| a.limits.as_ref())
                .map(|l| l.expires),
        )
        .map_err(plain)?;
        let mut session = host
            .session
            .take()
            .ok_or_else(|| plain(Error::Disconnected))?;
        let (bound, run) = if let Some(a) = &approval {
            let started: BeginReply = if let Some(limits) = &a.limits {
                session
                    .call(
                        "qualify_begin",
                        QualifyBeginParams {
                            endpoint,
                            max_requests: limits.max_requests,
                            remaining_ms: limits
                                .expires
                                .saturating_duration_since(Instant::now())
                                .as_millis()
                                .min(u64::MAX as u128)
                                as u64,
                            exclusive_use: true,
                            identifier_unload_race: true,
                            experimental_idle: true,
                        },
                    )
                    .map_err(|err| {
                        let detail = session.take_detail();
                        (err, detail)
                    })?
            } else {
                session
                    .call(
                        "operator_begin",
                        OperatorBeginParams {
                            endpoint,
                            exclusive_use: true,
                            identifier_unload_race: true,
                            experimental_idle: true,
                            allow_remote_backend: host.allow_remote_backend,
                        },
                    )
                    .map_err(|err| {
                        let detail = session.take_detail();
                        (err, detail)
                    })?
            };
            if started.run.len() != 48 || !started.run.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(plain(Error::Protocol));
            }
            (
                Endpoint {
                    endpoint: started.endpoint,
                },
                Some(format!("mr-{}", started.run)),
            )
        } else {
            let bound = session
                .call("sim_listen", EndpointParams { endpoint })
                .map_err(|err| {
                    let detail = session.take_detail();
                    (err, detail)
                })?;
            (bound, None)
        };
        if bound.endpoint != endpoint {
            return Err(plain(Error::Endpoint));
        }
        let first: Snapshot = session.call("snapshot", EmptyParams {}).map_err(|err| {
            let detail = session.take_detail();
            (err, detail)
        })?;
        if !first.idle || first.epoch == 0 || (approval.is_some() && !first.resident.is_null()) {
            return Err(plain(Error::Unverified));
        }
        let startup_blocked = journal.stage() != Stage::Empty || !first.resident.is_null();
        let stats = Metrics {
            startup_stage: Some(journal.stage()),
            startup_resident: !first.resident.is_null(),
            blocked_reason: startup_blocked.then_some(BlockReason::StartupResidencyOrJournal),
            blocked_detail: startup_block_detail(journal.stage(), !first.resident.is_null()),
            blocked: startup_blocked,
            ..Metrics::default()
        };
        let closing = session.closing.clone();
        let backend = Backend {
            journal,
            session: Some(session),
            epoch: first.epoch,
            owned: Value::Null,
            next: 0,
            run,
            last_detail: None,
        };
        let body_limit = 9 + host
            .config
            .profiles
            .iter()
            .map(|p| p.max_parallel as usize)
            .max()
            .unwrap_or(1);
        Ok(Arc::new(Self {
            routing: RwLock::new(ActiveRouting {
                active_preset: default_preset.clone(),
                routes: default_routes.clone(),
            }),
            default_preset,
            default_routes,
            presets,
            diagnostics: Default::default(),
            approval,
            cancel_mode,
            endpoint,
            stats: Mutex::new(stats),
            // Active + eight FIFO waiters + one reader to reach queue-full handling.
            body_slots: Semaphore::new(body_limit),
            closing,
            backend: Arc::new(Mutex::new(backend)),
            wake: Notify::new(),
        }))
    }
    pub fn abort_enabled(&self) -> bool {
        self.cancel_mode == CancelMode::Abort
    }
    pub fn mode(&self) -> &'static str {
        match &self.approval {
            None => "simulation",
            Some(a) if a.limits.is_some() => "qualification",
            Some(_) => "operator",
        }
    }
    pub fn limits(&self) -> Option<&Limits> {
        self.approval.as_ref()?.limits.as_ref()
    }
    pub fn cleanup_operator(&self) -> Result<String> {
        if self.mode() != "operator" {
            return Err(Error::Blocked);
        }
        {
            let stats = self.stats.lock().unwrap();
            if !stats.draining
                || stats.blocked
                || stats.queued != 0
                || stats.active != 0
                || stats.failed != 0
                || stats.admitted != stats.completed + stats.canceled_active
            {
                return Err(Error::Blocked);
            }
        }
        let mut backend = self.backend.lock().unwrap();
        backend.inspect()?;
        if !backend.owned.is_null() {
            backend.unload(&self.stats)?;
        }
        let digest = backend.journal.completion_hash()?;
        drop(backend.session.take());
        Ok(digest)
    }
    pub fn drain(&self) {
        self.stats.lock().unwrap().draining = true;
        self.wake.notify_waiters();
    }
    pub fn switch_preset(&self, preset_id: Option<&str>) -> Result<()> {
        let (active_preset, routes) = match preset_id {
            None => (self.default_preset.clone(), &self.default_routes),
            Some(id) => (
                Some(id.to_owned()),
                self.presets.get(id).ok_or(Error::Config)?,
            ),
        };
        let m = self.stats.lock().unwrap();
        if m.active != 0
            || m.queued != 0
            || m.draining
            || m.blocked
            || self.closing.load(Ordering::Acquire)
        {
            return Err(Error::Busy);
        }
        *self.routing.write().unwrap() = ActiveRouting {
            active_preset,
            routes: routes.clone(),
        };
        Ok(())
    }

    pub fn capacity_report<'a>(&'a self, m: &'a Metrics) -> CapacityReport<'a> {
        let routes = self
            .routing
            .read()
            .unwrap()
            .routes
            .iter()
            .map(|(id, t)| {
                (
                    id.clone(),
                    RouteCapacityReport {
                        profile: t.profile.clone(),
                        context: t.context,
                        max_parallel: t.max_parallel,
                        unified_kv_cache: t.unified,
                        switch_grace_ms: t.grace,
                        output_cap: t.cap,
                    },
                )
            })
            .collect();
        CapacityReport {
            max_resident_profiles: 1,
            resident_profile: if m.blocked {
                None
            } else {
                m.coord.resident.as_deref()
            },
            active: m.active,
            peak_active: m.peak_active,
            queued: m.queued,
            reserved_kv_tokens: m.reserved_kv_tokens,
            routes,
            active_prompt_processing: m.active_prompt_processing,
            active_generating: m.active_generating,
            active_draining: m.active_draining,
            active_cancelling: m.active_cancelling,
        }
    }

    pub fn capacity(&self, m: &Metrics) -> Value {
        serde_json::to_value(self.capacity_report(m)).unwrap_or(Value::Null)
    }

    pub fn status_payload<'a>(&'a self, m: &'a Metrics) -> HttpStatusPayload<'a> {
        HttpStatusPayload {
            version: crate::version::BUILD_VERSION,
            metrics: m,
            phase_elapsed_ms: m.phase_elapsed_ms(),
            capacity: self.capacity_report(m),
        }
    }
    pub async fn acquire(
        self: &Arc<Self>,
        target: &Target,
        preset: Option<&str>,
        prompt: u64,
        cap: u32,
        until: Option<tokio::time::Instant>,
    ) -> Result<Lease> {
        let start = Instant::now();
        const TEMPLATE_MARGIN: u64 = 512;
        let kv = (prompt + u64::from(cap) + TEMPLATE_MARGIN).min(target.context.into());
        let mut waiter = Waiting {
            scheduler: self,
            id: None,
        };
        let mut reason = QueueReason::None;
        loop {
            // Register before checking state so a completion cannot be lost.
            let notified = self.wake.notified();
            let deadline = {
                let mut m = self.stats.lock().unwrap();
                if until.is_some_and(|end| tokio::time::Instant::now() >= end) {
                    return Err(Error::Timeout);
                }
                if m.blocked || m.draining || crate::control::interrupted() {
                    if let Some(id) = waiter.id.take() {
                        m.remove(id);
                        m.blocked_waiters += 1;
                    }
                    return Err(Error::Blocked);
                }
                let id = if let Some(id) = waiter.id {
                    id
                } else {
                    // A switch during ingress invalidates the already computed token limits.
                    if self.routing.read().unwrap().active_preset.as_deref() != preset {
                        return Err(Error::Busy);
                    }
                    if m.queued >= 8 {
                        m.overflow += 1;
                        return Err(Error::Busy);
                    }
                    m.coord.next += 1;
                    let id = m.coord.next;
                    m.coord.queue.push_back((id, target.profile.clone()));
                    m.queued += 1;
                    waiter.id = Some(id);
                    id
                };
                let (eligible, deadline, why) = m.eligible(id, target, kv);
                if eligible {
                    if let Some(a) = self
                        .limits()
                        .filter(|a| Instant::now() >= a.expires || m.admitted >= a.max_requests)
                    {
                        // The final active lease must still verify quiescence.
                        if m.active > 0 {
                            return Err(Error::Blocked);
                        }
                        m.blocked_reason = Some(BlockReason::QualificationLimit);
                        m.blocked_detail.get_or_insert_with(|| {
                            if Instant::now() >= a.expires {
                                format!("qualification time window ({}s) expired", a.seconds)
                            } else {
                                format!("qualification request limit ({}) reached", a.max_requests)
                            }
                        });
                        m.blocked = true;
                        self.wake.notify_waiters();
                        return Err(Error::Blocked);
                    }
                    if m.coord.queue[0].0 != id {
                        m.coord.coalesced += 1;
                    } else {
                        m.coord.grace_end = None;
                        m.coord.coalesced = 0;
                    }
                    m.remove(id);
                    waiter.id = None;
                    let instance = match &m.coord.state {
                        State::Serving(instance) => Some(instance.clone()),
                        _ => None,
                    };
                    if instance.is_some() {
                        m.reused += 1;
                        m.resident_requests += 1;
                    } else {
                        m.coord.state = State::Transitioning;
                        m.coord.grace_ms = target.grace;
                    }
                    m.active += 1;
                    m.peak_active = m.peak_active.max(m.active);
                    m.reserved_kv_tokens += kv;
                    m.admitted += 1;
                    m.queue_us += start.elapsed().as_micros();
                    self.wake.notify_waiters();
                    return Ok(Lease {
                        scheduler: self.clone(),
                        id,
                        kv,
                        instance,
                        info: Admission {
                            active_slots: m.active,
                            peak_active: m.peak_active,
                            reserved_kv_tokens: m.reserved_kv_tokens,
                            queue_reason: reason,
                            lifecycle: "reuse",
                            ..Default::default()
                        },
                        timeout: None,
                        finished: false,
                        canceled: false,
                        aborted: false,
                        pending_abort_registered: false,
                        started: None,
                        reason: BlockReason::PreparationFailedOrCancelled,
                        detail: None,
                    });
                }
                reason = why;
                deadline
            };
            if let Some(end) = until.into_iter().chain(deadline.map(Into::into)).min() {
                let _ = tokio::time::timeout_at(end, notified).await;
            } else {
                notified.await;
            }
        }
    }
    pub fn invalid_response(&self, detail: impl Into<String>) {
        let mut m = self.stats.lock().unwrap();
        m.blocked = true;
        m.blocked_reason
            .get_or_insert(BlockReason::InferenceFailedOrCancelled);
        if m.blocked_detail.is_none() {
            m.blocked_detail = crate::ipc::sanitize_detail(&detail.into());
        }
        self.wake.notify_waiters();
    }
    pub fn phase(&self, id: u64, phase: Phase) {
        let mut m = self.stats.lock().unwrap();
        if let Some(current) = m.coord.phases.get_mut(&id)
            && !matches!(*current, Phase::Draining | Phase::Cancelling)
        {
            *current = phase;
            m.aggregate();
        }
    }
    pub fn add_generating_chunks(&self, count: u64) {
        let mut m = self.stats.lock().unwrap();
        if m.phase == Phase::Generating {
            m.phase_chunks = m.phase_chunks.saturating_add(count);
        }
    }
}

#[derive(Default)]
enum State {
    #[default]
    Empty,
    Transitioning,
    Serving(String),
    VerifyingIdle,
    Resident,
}
// The metrics mutex also protects all admission decisions. Blocked is an
// absorbing flag orthogonal to the state of surviving exchanges.
#[derive(Default)]
struct Coordinator {
    state: State,
    resident: Option<String>,
    next: u64,
    queue: std::collections::VecDeque<(u64, String)>,
    phases: BTreeMap<u64, Phase>,
    grace_ms: u64,
    grace_end: Option<Instant>,
    coalesced: u8,
    pending_aborts: usize,
    abort_stage: Option<AbortStage>,
    abort_settled_gen: u64,
}
impl Metrics {
    fn remove(&mut self, id: u64) {
        self.coord.queue.retain(|(i, _)| *i != id);
        self.queued -= 1;
    }
    fn eligible(&self, id: u64, t: &Target, kv: u64) -> (bool, Option<Instant>, QueueReason) {
        let c = &self.coord;
        let (head, profile) = &c.queue[0];
        if matches!(c.state, State::Transitioning | State::VerifyingIdle) || c.pending_aborts > 0 {
            return (false, None, QueueReason::SlotBusy);
        }
        let mut deadline = None;
        let mut next = *head;
        if let Some(resident) = &c.resident
            && profile != resident
        {
            if let Some(end) = c
                .grace_end
                .filter(|end| *end > Instant::now() && c.coalesced < 2)
            {
                deadline = Some(end);
                next = c
                    .queue
                    .iter()
                    .find(|(_, p)| p == resident)
                    .map_or(0, |(i, _)| *i);
            } else if self.active > 0 {
                return (false, None, QueueReason::ProfileDrain);
            }
        }
        if next != id {
            return (
                false,
                deadline,
                if profile != &t.profile || deadline.is_some() {
                    QueueReason::ProfileDrain
                } else {
                    QueueReason::SlotBusy
                },
            );
        }
        if self.active >= t.max_parallel as usize {
            return (false, deadline, QueueReason::SlotBusy);
        }
        if self.reserved_kv_tokens + kv > u64::from(t.context) {
            return (false, deadline, QueueReason::KvBudget);
        }
        (true, None, QueueReason::None)
    }
    fn aggregate(&mut self) {
        let count = |p| self.coord.phases.values().filter(|&&x| x == p).count();
        self.active_prompt_processing = count(Phase::PromptProcessing);
        self.active_generating = count(Phase::Generating);
        self.active_draining = count(Phase::Draining);
        self.active_cancelling = count(Phase::Cancelling);
        let p = if self.active_generating > 0 {
            Phase::Generating
        } else if self.active_prompt_processing > 0 {
            Phase::PromptProcessing
        } else if self.active_cancelling > 0 {
            Phase::Cancelling
        } else if self.active_draining > 0 {
            Phase::Draining
        } else {
            return;
        };
        if p != self.phase {
            self.set_phase(p, None);
        }
    }
}
struct Waiting<'a> {
    scheduler: &'a Scheduler,
    id: Option<u64>,
}
impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            let mut m = self.scheduler.stats.lock().unwrap();
            m.remove(id);
            m.canceled_waiters += 1;
            self.scheduler.wake.notify_waiters();
        }
    }
}
#[derive(Default, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum QueueReason {
    #[default]
    None,
    SlotBusy,
    KvBudget,
    ProfileDrain,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Admission {
    pub active_slots: usize,
    pub peak_active: usize,
    pub reserved_kv_tokens: u64,
    pub queue_reason: QueueReason,
    pub lifecycle: &'static str,
    pub load_us: u128,
    pub unload_us: u128,
}
pub(crate) type TimeoutProbe = Box<dyn Fn() -> Option<(BlockReason, String)> + Send + Sync>;

pub(crate) struct Lease {
    scheduler: Arc<Scheduler>,
    pub id: u64,
    kv: u64,
    instance: Option<String>,
    pub info: Admission,
    pub timeout: Option<TimeoutProbe>,
    finished: bool,
    canceled: bool,
    aborted: bool,
    pending_abort_registered: bool,
    started: Option<Instant>,
    pub reason: BlockReason,
    pub detail: Option<String>,
}
impl Lease {
    pub fn set_detail(&mut self, msg: impl Into<String>) {
        self.detail = crate::ipc::sanitize_detail(&msg.into());
    }
    pub async fn prepare(&mut self, target: &Target) -> Result<String> {
        if let Some(instance) = self.instance.take() {
            return Ok(instance);
        }
        let s = self.scheduler.clone();
        let profile = target.clone();
        let start = Instant::now();
        let mut info = self.info;
        let (result, info, detail) = tokio::task::spawn_blocking(move || {
            let mut backend = s.backend.lock().unwrap();
            let result = backend.prepare(&profile, &s.stats, &mut info);
            let detail = if result.is_err() {
                backend.take_detail()
            } else {
                None
            };
            (result, info, detail)
        })
        .await
        .map_err(|_| {
            self.set_detail("preparation task interrupted");
            Error::Disconnected
        })?;
        self.info = info;
        let mut m = self.scheduler.stats.lock().unwrap();
        m.prepare_us += start.elapsed().as_micros();
        let instance = match result {
            Ok(instance) => instance,
            Err(error) => {
                self.detail = detail.or_else(|| Some(format!("preparation failed ({error:?})")));
                return Err(error);
            }
        };
        m.coord.state = State::Serving(instance.clone());
        self.scheduler.wake.notify_waiters();
        Ok(instance)
    }
    pub fn attempt(&mut self) {
        self.started = Some(Instant::now());
        let mut m = self.scheduler.stats.lock().unwrap();
        m.attempts += 1;
        m.coord.phases.insert(self.id, Phase::PromptProcessing);
        m.aggregate();
    }
    pub async fn finish(mut self, canceled: bool) -> Result<()> {
        self.reason = BlockReason::QuiescenceUnverified;
        self.detail = None;
        self.canceled = canceled;
        let s = self.scheduler.clone();
        {
            let mut m = s.stats.lock().unwrap();
            // Release non-final slots under this lock: two simultaneous
            // completions must never both skip the final inspection.
            if m.active > 1 || m.blocked {
                self.release(&mut m, true);
                return Ok(());
            }
            m.coord.state = State::VerifyingIdle;
            m.coord.phases.remove(&self.id);
            m.aggregate();
            m.set_phase(Phase::Verifying, None);
        }
        let backend = s.backend.clone();
        let (result, detail) = tokio::task::spawn_blocking(move || {
            let mut backend = backend.lock().unwrap();
            let result = backend.inspect().and_then(|()| {
                backend.journal.record(Stage::Resident).inspect_err(|_| {
                    backend.set_detail("post-inference journal write failed");
                })
            });
            let detail = if result.is_err() {
                backend.take_detail()
            } else {
                None
            };
            (result, detail)
        })
        .await
        .map_err(|_| {
            self.set_detail("post-inference idle verification task interrupted");
            Error::Disconnected
        })?;
        if let Err(error) = result {
            self.detail = detail.or_else(|| {
                Some(format!(
                    "post-inference idle verification failed ({error:?})"
                ))
            });
            return Err(error);
        }
        self.release(&mut s.stats.lock().unwrap(), true);
        Ok(())
    }
    pub async fn finish_aborted(mut self, stage: AbortStage) -> Result<u128> {
        self.reason = BlockReason::CancellationUnverified;
        self.detail = None;
        self.canceled = true;
        self.aborted = true;
        let s = self.scheduler.clone();
        let wave_gen = {
            let mut m = s.stats.lock().unwrap();
            if m.blocked {
                self.release(&mut m, true);
                return Ok(0);
            }
            m.coord.phases.insert(self.id, Phase::Cancelling);
            m.coord.pending_aborts += 1;
            self.pending_abort_registered = true;
            m.coord.abort_stage = Some(m.coord.abort_stage.map_or(stage, |cur| cur.merge(stage)));
            m.aggregate();
            let settled_gen = m.coord.abort_settled_gen;
            s.wake.notify_waiters();
            settled_gen
        };
        let effective_stage = loop {
            let notified = s.wake.notified();
            {
                let mut m = s.stats.lock().unwrap();
                if m.blocked || m.coord.abort_settled_gen != wave_gen {
                    self.release(&mut m, true);
                    return Ok(0);
                }
                if m.active == m.coord.pending_aborts
                    && !matches!(m.coord.state, State::VerifyingIdle)
                {
                    let eff = m.coord.abort_stage.unwrap_or(stage);
                    m.coord.state = State::VerifyingIdle;
                    m.coord.phases.remove(&self.id);
                    m.aggregate();
                    m.set_phase(Phase::Verifying, None);
                    break eff;
                }
            }
            notified.await;
        };
        let settle_start = Instant::now();
        let backend = s.backend.clone();
        let (result, detail) = tokio::task::spawn_blocking(move || {
            let mut backend = backend.lock().unwrap();
            let result = backend.wait_idle(effective_stage).and_then(|_| {
                backend.journal.record(Stage::Resident).inspect_err(|_| {
                    backend.set_detail("post-cancel journal write failed");
                })
            });
            let detail = if result.is_err() {
                backend.take_detail()
            } else {
                None
            };
            (result, detail)
        })
        .await
        .map_err(|_| {
            self.set_detail("post-cancel idle verification task interrupted");
            Error::Disconnected
        })?;
        if let Err(error) = result {
            self.detail = detail
                .or_else(|| Some(format!("post-cancel idle verification failed ({error:?})")));
            return Err(error);
        }
        let settle_us = settle_start.elapsed().as_micros();
        {
            let mut m = s.stats.lock().unwrap();
            m.coord.abort_settled_gen = m.coord.abort_settled_gen.wrapping_add(1);
            m.coord.abort_stage = None;
            self.release(&mut m, true);
        }
        Ok(settle_us)
    }
    fn release(&mut self, m: &mut Metrics, success: bool) {
        self.finished = true;
        if self.pending_abort_registered {
            self.pending_abort_registered = false;
            m.coord.pending_aborts = m.coord.pending_aborts.saturating_sub(1);
            if m.coord.pending_aborts == 0 {
                m.coord.abort_stage = None;
            }
        }
        m.active -= 1;
        m.reserved_kv_tokens -= self.kv;
        m.coord.phases.remove(&self.id);
        m.aggregate();
        if m.active == 0 {
            m.set_phase(Phase::Idle, None);
            if success && !m.blocked {
                let c = &mut m.coord;
                c.state = State::Resident;
                if c.queue
                    .front()
                    .is_none_or(|(_, p)| Some(p) == c.resident.as_ref())
                {
                    c.coalesced = 0;
                }
                if c.coalesced == 0 {
                    c.grace_end =
                        Some(Instant::now() + std::time::Duration::from_millis(c.grace_ms));
                }
            }
        }
        if let Some(t) = self.started {
            m.response_us += t.elapsed().as_micros();
        }
        if !success {
            m.failed += 1;
            m.drain_failed |= m.draining || crate::control::interrupted();
            m.blocked_reason.get_or_insert(self.reason);
            if m.blocked_detail.is_none() {
                m.blocked_detail = self.detail.take();
            }
            m.blocked = true;
        } else if self.canceled {
            m.canceled_active += 1;
            if self.aborted {
                m.aborted_active += 1;
            }
            crate::live::diagnostic("cancellation_settled");
        } else {
            m.completed += 1;
        }
        if !m.blocked
            && m.active == 0
            && let Some(a) = self
                .scheduler
                .limits()
                .filter(|a| m.admitted >= a.max_requests)
        {
            m.blocked_reason = Some(BlockReason::QualificationLimit);
            m.blocked_detail.get_or_insert_with(|| {
                format!("qualification request limit ({}) reached", a.max_requests)
            });
            m.blocked = true;
        }
        self.scheduler.wake.notify_waiters();
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        if !self.finished {
            if let Some((reason, detail)) = self.timeout.as_ref().and_then(|f| f()) {
                self.reason = reason;
                self.detail = crate::ipc::sanitize_detail(&detail);
            } else if self.detail.is_none() {
                let fallback = match self.reason {
                    BlockReason::PreparationFailedOrCancelled => {
                        Some("preparation cancelled or failed before inference")
                    }
                    BlockReason::InferenceFailedOrCancelled => {
                        Some("inference failed or connection closed before completion")
                    }
                    BlockReason::QuiescenceUnverified => {
                        Some("post-inference idle verification failed")
                    }
                    BlockReason::CancellationUnverified => {
                        Some("post-cancel idle verification failed")
                    }
                    _ => None,
                };
                if let Some(msg) = fallback {
                    self.detail = Some(msg.to_owned());
                }
            }
            let s = self.scheduler.clone();
            let (reason, detail) = {
                let mut m = s.stats.lock().unwrap();
                self.release(&mut m, false);
                (
                    m.blocked_reason.unwrap_or(self.reason),
                    m.blocked_detail.clone(),
                )
            };
            crate::live::blocked(reason, detail.as_deref());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Metrics;
    use crate::control::{Phase, format_phase};
    #[test]
    fn verified_history_distinguishes_reloads_from_transitions() {
        let mut m = Metrics::default();
        for id in ["a", "a", "b", "b", "a"] {
            m.verified_load(id)
        }
        assert_eq!((m.startup, m.reloads, m.transitions), (1, 2, 2));
    }
    #[test]
    fn phase_transitions_and_load_progress_reset_cleanly() {
        let mut m = Metrics::default();
        assert_eq!(m.phase, Phase::Idle);
        assert_eq!(m.load_progress, None);
        m.set_phase(Phase::Loading, Some("developer"));
        assert_eq!(m.active_profile.as_deref(), Some("developer"));
        assert_eq!(m.load_progress, Some(0));
        m.load_progress = Some(42);
        assert_eq!(
            format_phase(
                m.phase,
                m.active_profile.as_deref(),
                m.load_progress,
                m.phase_chunks,
                9500,
                1
            )
            .as_deref(),
            Some("loading developer 42% (9s)")
        );
        m.set_phase(Phase::PromptProcessing, None);
        assert_eq!(m.active_profile.as_deref(), Some("developer"));
        assert_eq!(m.load_progress, None);
        assert_eq!(m.phase_chunks, 0);
        assert_eq!(
            format_phase(
                m.phase,
                m.active_profile.as_deref(),
                m.load_progress,
                m.phase_chunks,
                12000,
                1
            )
            .as_deref(),
            Some("prompt processing developer (12s)")
        );
        m.set_phase(Phase::Generating, None);
        m.phase_chunks = 1;
        assert_eq!(
            format_phase(
                m.phase,
                m.active_profile.as_deref(),
                m.load_progress,
                m.phase_chunks,
                400,
                1
            )
            .as_deref(),
            Some("generating developer (1 chunk)")
        );
        m.phase_chunks = 142;
        assert_eq!(
            format_phase(
                m.phase,
                m.active_profile.as_deref(),
                m.load_progress,
                m.phase_chunks,
                18_200,
                2
            )
            .as_deref(),
            Some("generating developer (142 chunks, 18s) [2 active]")
        );
        #[derive(serde::Serialize)]
        struct MetricsSnapshot<'a> {
            #[serde(flatten)]
            metrics: &'a Metrics,
            phase_elapsed_ms: u64,
        }
        let snap = serde_json::to_value(MetricsSnapshot {
            metrics: &m,
            phase_elapsed_ms: m.phase_elapsed_ms(),
        })
        .unwrap();
        assert_eq!(snap["phase"], "generating");
        assert_eq!(snap["active_profile"], "developer");
        assert_eq!(snap["phase_chunks"], 142);
        assert!(snap["phase_elapsed_ms"].is_u64());
        m.set_phase(Phase::Idle, None);
        assert_eq!(m.active_profile, None);
        assert_eq!(m.load_progress, None);
        assert_eq!(m.phase_chunks, 0);
        assert_eq!(format_phase(m.phase, None, None, 0, 0, 1), None);
        assert_eq!(
            format_phase(Phase::Cancelling, Some("developer"), None, 0, 3_000, 1).as_deref(),
            Some("cancelling developer (3s)")
        );
    }

    #[test]
    fn pending_aborts_block_new_admissions_and_merge_strictest_stage() {
        use super::{AbortStage, QueueReason, Target};
        assert_eq!(
            AbortStage::Streaming.merge(AbortStage::Streaming),
            AbortStage::Streaming
        );
        assert_eq!(
            AbortStage::Streaming.merge(AbortStage::BeforeHeaders),
            AbortStage::BeforeHeaders
        );
        assert_eq!(
            AbortStage::BeforeHeaders.merge(AbortStage::Streaming),
            AbortStage::BeforeHeaders
        );

        let target = Target {
            profile_index: 0,
            profile: "developer".into(),
            model: "m".into(),
            context: 131_072,
            settings: serde_json::Value::Null.into(),
            cap: 16_384,
            max_parallel: 2,
            unified: true,
            grace: 0,
        };
        let mut m = Metrics::default();
        m.coord.resident = Some("developer".into());
        m.coord.state = super::State::Serving("inst-1".into());
        m.active = 1;
        m.coord.queue.push_back((1, "developer".into()));
        assert!(m.eligible(1, &target, 16_384).0);
        m.coord.pending_aborts = 1;
        let (ok, _, reason) = m.eligible(1, &target, 16_384);
        assert!(!ok);
        assert!(matches!(reason, QueueReason::SlotBusy));
    }
}

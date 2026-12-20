//! Simulation and operator qualification share FIFO, never mutation methods.
use crate::control::{BlockReason, Phase};
use crate::recovery::{Journal, Stage};
use crate::{Applied, Error, Result, Supervisor, ipc::Session};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Instant,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub(crate) struct Approval {
    pub digest: String,
    pub limits: Option<Limits>,
    pub desktop_close: bool,
    pub _endpoint_guard: std::os::windows::io::OwnedHandle,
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
    pub queued: usize,
    pub blocked: bool,
    pub blocked_reason: Option<BlockReason>,
    pub draining: bool,
    #[serde(skip)]
    pub drain_failed: bool,
    pub admitted: u64,
    pub startup: u64,
    pub transitions: u64,
    pub reloads: u64,
    pub reused: u64,
    pub attempts: u64,
    pub completed: u64,
    pub canceled_waiters: u64,
    pub canceled_active: u64,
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
    pub(crate) fn snapshot_json(&self) -> Value {
        let mut value = json!(self);
        if let Some(map) = value.as_object_mut() {
            map.insert("phase_elapsed_ms".into(), json!(self.phase_elapsed_ms()));
        }
        value
    }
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
}

impl Backend {
    fn verify(&mut self, expected: &Value) -> Result<()> {
        let s: Snapshot = self
            .session
            .as_mut()
            .ok_or(Error::Disconnected)?
            .call("snapshot", json!({}))?;
        if !s.idle || s.epoch != self.epoch || s.resident != *expected {
            return Err(Error::Unverified);
        }
        Ok(())
    }
    fn inspect(&mut self) -> Result<()> {
        self.verify(&self.owned.clone())
    }
    fn change_with_progress(
        &mut self,
        method: &str,
        params: Value,
        on_progress: impl FnMut(u8),
    ) -> Result<()> {
        let applied: Applied = self
            .session
            .as_mut()
            .ok_or(Error::Disconnected)?
            .call_with_progress(method, params, on_progress)?;
        if !applied.applied {
            return Err(Error::Unverified);
        }
        Ok(())
    }
    fn change(&mut self, method: &str, params: Value) -> Result<()> {
        self.change_with_progress(method, params, |_| {})
    }
    fn unload(&mut self, stats: &Mutex<Metrics>) -> Result<()> {
        if stats.lock().unwrap().blocked {
            return Err(Error::Blocked);
        }
        let unloading_profile = self.owned["profile"].as_str().map(str::to_owned);
        stats
            .lock()
            .unwrap()
            .set_phase(Phase::Unloading, unloading_profile.as_deref());
        self.journal.record(Stage::Unloading)?;
        if stats.lock().unwrap().blocked {
            return Err(Error::Blocked);
        }
        let started = Instant::now();
        self.change(
            if self.run.is_some() {
                "qualify_unload"
            } else {
                "sim_unload"
            },
            json!({"epoch":self.epoch,"instance":self.owned["instance"]}),
        )?;
        stats
            .lock()
            .unwrap()
            .set_phase(Phase::Verifying, unloading_profile.as_deref());
        self.verify(&Value::Null)?;
        self.journal.record(Stage::Empty)?;
        self.owned = Value::Null;
        stats.lock().unwrap().verified_unload_us += started.elapsed().as_micros();
        Ok(())
    }
    fn prepare(&mut self, target: &Target, stats: &Mutex<Metrics>) -> Result<String> {
        stats
            .lock()
            .unwrap()
            .set_phase(Phase::Verifying, Some(&target.profile));
        self.inspect()?;
        if self.owned["profile"] == target.profile {
            stats.lock().unwrap().reused += 1;
        } else {
            if !self.owned.is_null() {
                self.unload(stats)?;
            }
            self.next = self.next.checked_add(1).ok_or(Error::Blocked)?;
            let intended = json!({
                "profile": target.profile, "model": target.model,
                "context": target.context, "settings": target.settings,
                "instance": format!("{}-{}", self.run.as_deref().unwrap_or("simulation"), self.next)
            });
            if stats.lock().unwrap().blocked {
                return Err(Error::Blocked);
            }
            self.journal.record(Stage::Loading)?;
            if stats.lock().unwrap().blocked {
                return Err(Error::Blocked);
            }
            stats
                .lock()
                .unwrap()
                .set_phase(Phase::Loading, Some(&target.profile));
            let started = Instant::now();
            self.change_with_progress(
                if self.run.is_some() {
                    "qualify_load"
                } else {
                    "sim_load"
                },
                json!({"epoch":self.epoch,"resident":intended}),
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
            self.verify(&intended)?;
            self.journal.record(Stage::Resident)?;
            self.owned = intended;
            let mut metrics = stats.lock().unwrap();
            metrics.verified_load_us += started.elapsed().as_micros();
            metrics.verified_load(&target.profile);
        }
        if stats.lock().unwrap().blocked {
            return Err(Error::Blocked);
        }
        self.journal.record(Stage::Serving)?;
        self.owned["instance"]
            .as_str()
            .map(str::to_owned)
            .ok_or(Error::Unverified)
    }
}

#[derive(Clone)]
pub(crate) struct Target {
    pub profile_index: usize,
    profile: String,
    model: String,
    pub context: u32,
    settings: Value,
    pub cap: u32,
}
pub(crate) struct Scheduler {
    pub routes: BTreeMap<String, Target>,
    pub diagnostics: crate::diagnostics::Recorder,
    pub endpoint: SocketAddr,
    pub approval: Option<Approval>,
    pub stats: Mutex<Metrics>,
    pub body_slots: Semaphore,
    backend: Arc<Mutex<Backend>>,
    gate: Arc<Semaphore>,
    pub closing: Arc<std::sync::atomic::AtomicBool>,
}
impl Scheduler {
    pub fn start(mut host: Supervisor, approval: Option<Approval>) -> Result<Arc<Self>> {
        if !host.plugin.manifest.capabilities.iter().any(|s| {
            s == if approval.is_some() {
                "qualification"
            } else {
                "simulation"
            }
        }) {
            return Err(Error::Unsupported);
        }
        let endpoint = host.config.backends[0].endpoint;
        if endpoint.ip() != std::net::Ipv4Addr::LOCALHOST {
            return Err(Error::Endpoint);
        }
        let mut routes = BTreeMap::new();
        for route in &host.config.routes {
            let (profile_index, p) = host
                .config
                .profiles
                .iter()
                .enumerate()
                .find(|(_, p)| p.id == route.profile)
                .ok_or(Error::Config)?;
            let model = host
                .config
                .models
                .iter()
                .find(|m| m.id == p.model)
                .ok_or(Error::Config)?;
            let settings: Value =
                serde_json::from_str(p.settings.get()).map_err(|_| Error::Config)?;
            routes.insert(
                route.id.clone(),
                Target {
                    profile_index,
                    profile: p.id.clone(),
                    model: model.key.clone(),
                    context: p.context,
                    settings,
                    cap: route.output_cap,
                },
            );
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
        )?;
        host.connect_until(
            approval
                .as_ref()
                .and_then(|a| a.limits.as_ref())
                .map(|l| l.expires),
        )?;
        let mut session = host.session.take().ok_or(Error::Disconnected)?;
        let (bound, run) = if let Some(a) = &approval {
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Started {
                endpoint: SocketAddr,
                run: String,
            }
            let mut params = json!({"endpoint":endpoint,"exclusive_use":true,"identifier_unload_race":true,"experimental_idle":true});
            let method = if let Some(limits) = &a.limits {
                params["max_requests"] = json!(limits.max_requests);
                params["remaining_ms"] = json!(
                    limits
                        .expires
                        .saturating_duration_since(Instant::now())
                        .as_millis()
                );
                "qualify_begin"
            } else {
                "operator_begin"
            };
            let started: Started = session.call(method, params)?;
            if started.run.len() != 48 || !started.run.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(Error::Protocol);
            }
            (
                Endpoint {
                    endpoint: started.endpoint,
                },
                Some(format!("mr-{}", started.run)),
            )
        } else {
            (
                session.call("sim_listen", json!({"endpoint":endpoint}))?,
                None,
            )
        };
        if bound.endpoint != endpoint {
            return Err(Error::Endpoint);
        }
        let first: Snapshot = session.call("snapshot", json!({}))?;
        if !first.idle || first.epoch == 0 || (approval.is_some() && !first.resident.is_null()) {
            return Err(Error::Unverified);
        }
        let stats = Metrics {
            startup_stage: Some(journal.stage()),
            startup_resident: !first.resident.is_null(),
            blocked_reason: (journal.stage() != Stage::Empty || !first.resident.is_null())
                .then_some(BlockReason::StartupResidencyOrJournal),
            blocked: journal.stage() != Stage::Empty || !first.resident.is_null(),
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
        };
        Ok(Arc::new(Self {
            routes,
            diagnostics: Default::default(),
            approval,
            endpoint,
            stats: Mutex::new(stats),
            // Active + eight FIFO waiters + one reader to reach queue-full handling.
            body_slots: Semaphore::new(10),
            closing,
            backend: Arc::new(Mutex::new(backend)),
            gate: Arc::new(Semaphore::new(1)),
        }))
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
        self.gate.close();
    }
    pub async fn acquire(self: &Arc<Self>, until: Option<tokio::time::Instant>) -> Result<Lease> {
        let start = Instant::now();
        {
            let mut m = self.stats.lock().unwrap();
            if m.blocked || m.draining || crate::control::interrupted() {
                return Err(Error::Blocked);
            }
            if m.queued >= 8 {
                m.overflow += 1;
                return Err(Error::Busy);
            }
            m.queued += 1;
        }
        let mut waiter = Waiting(Some(self));
        let acquire = self.gate.clone().acquire_owned();
        let permit = if let Some(end) = until {
            let permit = tokio::time::timeout_at(end, acquire)
                .await
                .map_err(|_| Error::Timeout)?;
            if tokio::time::Instant::now() >= end {
                return Err(Error::Timeout);
            }
            permit
        } else {
            acquire.await
        };
        let mut m = self.stats.lock().unwrap();
        m.queued -= 1;
        waiter.0 = None;
        if self
            .limits()
            .is_some_and(|a| Instant::now() >= a.expires || m.admitted >= a.max_requests)
        {
            m.blocked_reason = Some(BlockReason::QualificationLimit);
            m.blocked = true;
            self.gate.close();
        }
        if m.blocked || m.draining || crate::control::interrupted() || permit.is_err() {
            m.blocked_waiters += 1;
            return Err(Error::Blocked);
        }
        m.active = 1;
        m.admitted += 1;
        m.queue_us += start.elapsed().as_micros();
        Ok(Lease {
            scheduler: self.clone(),
            _permit: permit.map_err(|_| Error::Blocked)?,
            finished: false,
            canceled: false,
            started: None,
            reason: BlockReason::PreparationFailedOrCancelled,
        })
    }
    pub fn begin_generating(&self) {
        let mut m = self.stats.lock().unwrap();
        if m.phase == Phase::PromptProcessing {
            m.set_phase(Phase::Generating, None);
        }
    }
    pub fn add_generating_chunks(&self, count: u64) {
        if count == 0 {
            return;
        }
        let mut m = self.stats.lock().unwrap();
        if m.phase == Phase::Generating {
            m.phase_chunks = m.phase_chunks.saturating_add(count);
        }
    }
    pub fn begin_draining(&self) {
        let mut m = self.stats.lock().unwrap();
        if matches!(m.phase, Phase::PromptProcessing | Phase::Generating) {
            m.set_phase(Phase::Draining, None);
        }
    }
}
struct Waiting<'a>(Option<&'a Scheduler>);
impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        if let Some(s) = self.0 {
            let mut m = s.stats.lock().unwrap();
            m.queued -= 1;
            m.canceled_waiters += 1;
        }
    }
}

// Keep the gate through delivery or verified cancellation, including the
// final same-instance idle check. An unfinished lease always blocks.
pub(crate) struct Lease {
    scheduler: Arc<Scheduler>,
    _permit: OwnedSemaphorePermit,
    finished: bool,
    canceled: bool,
    started: Option<Instant>,
    pub reason: BlockReason,
}
impl Lease {
    pub async fn prepare(&mut self, target: &Target) -> Result<String> {
        let s = self.scheduler.clone();
        let profile = target.clone();
        let start = Instant::now();
        let result = tokio::task::spawn_blocking(move || {
            s.backend.lock().unwrap().prepare(&profile, &s.stats)
        })
        .await
        .map_err(|_| Error::Disconnected)?;
        self.scheduler.stats.lock().unwrap().prepare_us += start.elapsed().as_micros();
        result
    }
    pub fn attempt(&mut self) {
        self.started = Some(Instant::now());
        let mut m = self.scheduler.stats.lock().unwrap();
        m.attempts += 1;
        m.set_phase(Phase::PromptProcessing, None);
    }
    pub async fn finish(mut self, canceled: bool) -> Result<()> {
        self.reason = BlockReason::QuiescenceUnverified;
        self.scheduler
            .stats
            .lock()
            .unwrap()
            .set_phase(Phase::Verifying, None);
        let backend = self.scheduler.backend.clone();
        tokio::task::spawn_blocking(move || {
            let mut backend = backend.lock().unwrap();
            backend.inspect()?;
            backend.journal.record(Stage::Resident)
        })
        .await
        .map_err(|_| Error::Disconnected)??;
        self.canceled = canceled;
        self.finished = true;
        if canceled {
            crate::live::diagnostic("cancellation_settled");
        }
        Ok(())
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        let mut m = self.scheduler.stats.lock().unwrap();
        m.active = 0;
        m.set_phase(Phase::Idle, None);
        if let Some(t) = self.started {
            m.response_us += t.elapsed().as_micros()
        }
        if self.finished && self.canceled {
            m.canceled_active += 1;
        } else if self.finished {
            m.completed += 1;
            if self
                .scheduler
                .limits()
                .is_some_and(|a| m.completed >= a.max_requests)
            {
                m.blocked_reason = Some(BlockReason::QualificationLimit);
                m.blocked = true;
                self.scheduler.gate.close();
            }
        } else {
            m.failed += 1;
            m.drain_failed = m.draining || crate::control::interrupted();
            let reason = *m.blocked_reason.get_or_insert(self.reason);
            m.blocked = true;
            self.scheduler.gate.close();
            drop(m);
            crate::live::blocked(reason);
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
                9500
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
                12000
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
                400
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
                18_200
            )
            .as_deref(),
            Some("generating developer (142 chunks, 18s)")
        );
        let snap = m.snapshot_json();
        assert_eq!(snap["phase"], "generating");
        assert_eq!(snap["active_profile"], "developer");
        assert_eq!(snap["phase_chunks"], 142);
        assert!(snap["phase_elapsed_ms"].is_u64());
        m.set_phase(Phase::Idle, None);
        assert_eq!(m.active_profile, None);
        assert_eq!(m.load_progress, None);
        assert_eq!(m.phase_chunks, 0);
        assert_eq!(format_phase(m.phase, None, None, 0, 0), None);
    }
}

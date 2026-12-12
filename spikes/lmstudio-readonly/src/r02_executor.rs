//! Developer-only bounded R02 experiment. Never used by the default read-only probe.
use crate::{
    Error, UniqueValue,
    profile::{self, LoadSupplement, ValidatedProfile},
    r02_observer as observer,
    review_manifest::Manifest as Review,
    transport::{Client, ENDPOINT},
};
use serde_json::{Value, json};
use std::{
    net::SocketAddr,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const REFERENCES: [(&str, &[u8]); 2] = [
    (
        "reference/lmstudio/qwen4-q6-512k.load.json",
        include_bytes!("../../../reference/lmstudio/qwen4-q6-512k.load.json"),
    ),
    (
        "reference/lmstudio/qwen4-q6-64k.load.json",
        include_bytes!("../../../reference/lmstudio/qwen4-q6-64k.load.json"),
    ),
];
pub const TOTAL_SECONDS: u64 = 400;
pub const LOAD_SECONDS: u64 = 120;
pub const READ_SECONDS: u64 = 10;
pub const UNLOAD_SECONDS: u64 = 30;

pub fn epoch() -> Result<u64, Error> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| Error::State)
}
pub(crate) fn parse(bytes: &[u8]) -> Result<Value, Error> {
    if bytes.len() > crate::MAX_MESSAGE_BYTES {
        return Err(Error::TooLarge);
    }
    serde_json::from_slice::<UniqueValue>(bytes)
        .map(|v| v.0)
        .map_err(|_| Error::Malformed)
}
/// Fixed operation schema: full sources and all native values are bound verbatim.
pub fn plan(run: &str, model: &str, expires: u64, observation: &Value) -> Result<Value, Error> {
    observer::validate(observation)?;
    let review = Review::generate(run, model).map_err(|_| Error::InvalidResult)?;
    Ok(
        json!({"schema":"modelrelay-r02-executor-v2","run_uuid":run,"model_key":model,"expires_unix":expires,
        "endpoint":ENDPOINT,"profiles":review.json()["profiles"],"observer":observation,
        "limits":{"total_seconds":TOTAL_SECONDS,"load_seconds":LOAD_SECONDS,"read_seconds":READ_SECONDS,"unload_seconds":UNLOAD_SECONDS,"observer_seconds":observer::SECONDS,"max_message_bytes":crate::MAX_MESSAGE_BYTES,"retries":0},
        "operations":["require operator-cleared empty backend","Architect load; clean close; exact sole-resident full40 inspection; capture prediction config; bounded official SDK exact-instance full-config observation; Rust stable config bracket; idle+queued0; immediate reinspection; identifier unload; verify empty","Developer same sequence"],
        "risk_acceptance":"experimental identifier-only unload TOCTOU accepted under explicit operator exclusive-use assumption; neither native lease nor generation proof",
        "scope":"R02 Rust load/inspect/official SDK observe/unload only; no inference, proxy, adoption, cancel, restore, reconnect or service control",
        "result":"R02 lifecycle/config parity only under operator assumptions; effective hardware and cancellation NOT RUN"}),
    )
}
/// Receipt is an operator consent assertion, never a security capability or ownership receipt.
/// Plan does not generate one. Full manifest and token must have been separately reviewed.
pub fn authorize(manifest: &[u8], receipt: &[u8], token: &str, now: u64) -> Result<Value, Error> {
    let m = parse(manifest)?;
    let expires = m["expires_unix"].as_u64().ok_or(Error::InvalidResult)?;
    if expires <= now || expires - now < TOTAL_SECONDS || expires - now > 3600 {
        return Err(Error::Expired);
    }
    let expected = plan(
        m["run_uuid"].as_str().ok_or(Error::InvalidResult)?,
        m["model_key"].as_str().ok_or(Error::InvalidResult)?,
        expires,
        &m["observer"],
    )?;
    if m != expected {
        return Err(Error::InvalidResult);
    }
    let r = parse(receipt)?;
    if token.len() < 16
        || token.len() > 128
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        || r != json!({"schema":"modelrelay-r02-operator-consent-v1","reviewed_manifest":m,"approval_token":token,"operator_cleared_empty":true,"operator_exclusive_use_assumption":true,"accept_identifier_unload_toctou":true,"sdk_source_rechecked":"2.1.0 d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66"})
    {
        return Err(Error::State);
    }
    Ok(m)
}
fn disk(root: &Path) -> Result<(), Error> {
    for (path, bytes) in REFERENCES {
        if std::fs::read(root.join(path)).map_err(|_| Error::State)? != bytes {
            return Err(Error::InvalidResult);
        }
    }
    Ok(())
}
fn idle(v: &Value) -> bool {
    v.as_object().is_some_and(|o| o.len() == 2)
        && v["status"] == "idle"
        && v["queued"].as_u64() == Some(0)
}
pub(crate) struct Run<'a> {
    client: &'a mut Client,
    total: Instant,
    journal: &'a mut Journal,
    expires: u64,
    observation: &'a Value,
    observe: &'a mut dyn FnMut(&Value) -> Result<Value, Error>,
}
pub(crate) type EventSink = Arc<dyn Fn(&'static str, usize, u64) -> bool + Send + Sync>;

/// Serialize native and HTTP observations with the same size limit and failure latch.
/// Only durable records in the approved batch contribute to its in-memory reduction.
#[derive(Clone, Default)]
struct Journal(Arc<Mutex<Writer>>);
#[derive(Default)]
struct Writer {
    closed: bool,
    events: Option<Vec<Value>>,
    file: Option<std::fs::File>,
    bytes: usize,
}
impl Journal {
    fn new(file: Option<std::fs::File>, batch: bool) -> Self {
        Self(Arc::new(Mutex::new(Writer {
            file,
            events: batch.then(Vec::new),
            ..Writer::default()
        })))
    }
    fn record(&self, value: Value) -> Result<(), Error> {
        let mut writer = self.0.lock().map_err(|_| Error::State)?;
        if writer.closed {
            return Err(Error::State);
        }
        // A failed write or a terminal block forbids later transport drops
        // from extending the evidence after the report has been calculated.
        writer.closed = true;
        let terminal = value["event"] == "blocked_uncertain";
        writer.write(&value)?;
        if let Some(events) = &mut writer.events {
            events.push(value);
        }
        writer.closed = terminal;
        Ok(())
    }
    fn finish_batch(&self, m: &Value, directory: &Path) -> Result<Value, Error> {
        let terminal = self.record(json!({"event":"blocked_uncertain","backend_stop_requested":false,
            "recovery":"manual inspection only; no replay or automatic unload; journal is not ownership"}));
        let report = {
            let writer = self.0.lock().map_err(|_| Error::State)?;
            let events = writer.events.as_deref().ok_or(Error::State)?;
            crate::qualification_batch::report(m, events)
        };
        // Preserve the durable prefix on failure, even if the terminal write failed.
        crate::qualification_batch::write_result(directory, &report)?;
        terminal?;
        if report["functional"] == "BLOCKED" {
            return Err(Error::State);
        }
        Ok(report)
    }
}
impl Writer {
    fn write(&mut self, value: &Value) -> Result<(), Error> {
        use std::io::Write;
        let mut bytes = serde_json::to_vec(value).map_err(|_| Error::State)?;
        bytes.push(b'\n');
        self.bytes = self.bytes.checked_add(bytes.len()).ok_or(Error::TooLarge)?;
        if self.bytes > 16 * crate::MAX_MESSAGE_BYTES {
            return Err(Error::TooLarge);
        }
        if let Some(file) = &mut self.file {
            file.write_all(&bytes)
                .and_then(|_| file.flush())
                .and_then(|_| file.sync_data())
                .map_err(|_| Error::State)?;
        }
        Ok(())
    }
}
pub(crate) fn elapsed_us(start: Instant) -> u64 {
    start.elapsed().as_micros() as u64
}
impl Run<'_> {
    pub(crate) fn event_sink(&self, phase: &'static str) -> EventSink {
        let journal = self.journal.clone();
        Arc::new(move |event, admission_id, duration_us| {
            journal.record(json!({ "event":event, "phase":phase, "admission_id":admission_id, "duration_us":duration_us })).is_ok()
        })
    }
    fn bound(&mut self, seconds: u64) -> Result<(), Error> {
        if Instant::now() >= self.total {
            return Err(Error::Expired);
        }
        self.client.deadline(
            self.total
                .min(Instant::now() + Duration::from_secs(seconds)),
        );
        Ok(())
    }
    fn id(&self) -> Result<u32, Error> {
        self.client.session.ids.take().ok_or(Error::State)
    }
    fn rpc(
        &mut self,
        endpoint: &str,
        parameter: Option<Value>,
        seconds: u64,
    ) -> Result<Value, Error> {
        self.bound(seconds)?;
        let id = self.id()?;
        let mut request = json!({"type":"rpcCall","endpoint":endpoint,"callId":id});
        if let Some(p) = parameter {
            request["parameter"] = p;
        }
        self.client.send(request)?;
        let v = self.client.raw()?;
        if v["type"] != "rpcResult" || v["callId"].as_u64() != Some(id.into()) {
            return Err(Error::Correlation);
        }
        let size = v.as_object().ok_or(Error::Malformed)?.len();
        if endpoint == "unloadModel" {
            if size != 2 {
                return Err(Error::Unexpected);
            }
            Ok(Value::Null)
        } else {
            if size != 3 || v.get("result").is_none() {
                return Err(Error::Unexpected);
            }
            Ok(v["result"].clone())
        }
    }
    fn list(&mut self) -> Result<Vec<Value>, Error> {
        self.rpc("listLoaded", None, READ_SECONDS)?
            .as_array()
            .cloned()
            .ok_or(Error::InvalidResult)
    }
    fn empty(&mut self) -> Result<(), Error> {
        if !self.list()?.is_empty() {
            return Err(Error::State);
        }
        Ok(())
    }
    fn exact(&mut self, identity: &Value, profile: &ValidatedProfile) -> Result<Value, Error> {
        let list = self.list()?;
        if list.len() != 1 || !same(&list[0], identity) {
            return Err(Error::InvalidResult);
        }
        let config = self.rpc("getLoadConfig", Some(specifier(identity)), READ_SECONDS)?;
        if profile::fingerprint(&config).map_err(|_| Error::InvalidResult)?
            != profile::fingerprint(profile.native()).map_err(|_| Error::InvalidResult)?
        {
            return Err(Error::InvalidResult);
        }
        Ok(config)
    }
    fn cycle_with(
        &mut self,
        model: &str,
        p: &Value,
        root: &Path,
        work: &mut OwnedWork<'_>,
    ) -> Result<Value, Error> {
        disk(root)?;
        self.empty()?;
        let bytes = p["source_utf8"]
            .as_str()
            .ok_or(Error::InvalidResult)?
            .as_bytes();
        let profile = ValidatedProfile::with_supplement(bytes, LoadSupplement::EightCpuThreads)
            .map_err(|_| Error::InvalidResult)?;
        let identifier = p["temporary_identifier"]
            .as_str()
            .ok_or(Error::InvalidResult)?;
        self.bound(LOAD_SECONDS)?;
        let id = self.id()?;
        let started = Instant::now();
        self.journal.record(json!({"event":"load_intent","identifier":identifier,"model_key":model,"role":p["role"],"ownership":false}))?;
        if epoch()? >= self.expires || Instant::now() >= self.total {
            return Err(Error::Expired);
        }
        self.client.send(json!({"type":"channelCreate","endpoint":"loadModel","channelId":id,"creationParameter":{"modelKey":model,"identifier":identifier,"loadConfigStack":{"layers":[{"layerName":"apiOverride","config":profile.native()}]}}}))?;
        let mut resolved = false;
        let mut success = None;
        loop {
            let v = self.client.raw()?;
            if v["channelId"].as_u64() != Some(id.into()) {
                return Err(Error::Correlation);
            }
            let count = v.as_object().ok_or(Error::Malformed)?.len();
            if v["type"] == "channelClose" && count == 2 {
                break;
            }
            if v["type"] != "channelSend" || count != 3 || success.is_some() {
                return Err(Error::Unexpected);
            }
            let m = &v["message"];
            if m.as_object().map(|o| o.len()) != Some(2) {
                return Err(Error::Unexpected);
            }
            match m["type"].as_str() {
                Some("resolved") if !resolved && m["info"]["modelKey"] == model => {
                    resolved = true;
                }
                Some("progress")
                    if m["progress"]
                        .as_f64()
                        .is_some_and(|n| (0.0..=1.0).contains(&n)) => {}
                Some("success") if resolved && valid_identity(&m["info"], model, identifier) => {
                    self.journal.record(json!({"event":"load_success_unverified","identity":m["info"],"ownership":false}))?;
                    success = Some(m["info"].clone());
                }
                _ => return Err(Error::Unexpected),
            }
        }
        let identity = success.ok_or(Error::Unexpected)?;
        let load_us = elapsed_us(started);
        let check = Instant::now();
        // Only after clean close AND exact full config verification is this a run-created receipt.
        let load = self.exact(&identity, &profile)?;
        self.journal.record(json!({"event":"verified_config","load_us":load_us,"verification_us":elapsed_us(check),"identity":identity,"loadKV":load,"ownership":"current connection only; journal cannot authorize unload"}))?;
        let parity = Instant::now();
        let prediction = self.rpc(
            "getBasePredictionConfig",
            Some(specifier(&identity)),
            READ_SECONDS,
        )?;
        profile::fingerprint(&prediction).map_err(|_| Error::InvalidResult)?;
        let sdk = (self.observe)(&identity)?;
        observer::compare(&sdk, self.observation, &identity, &load, &prediction)?;
        self.exact(&identity, &profile)?;
        let after_prediction = self.rpc(
            "getBasePredictionConfig",
            Some(specifier(&identity)),
            READ_SECONDS,
        )?;
        if profile::fingerprint(&after_prediction).map_err(|_| Error::InvalidResult)?
            != profile::fingerprint(&prediction).map_err(|_| Error::InvalidResult)?
        {
            return Err(Error::InvalidResult);
        }
        self.journal.record(json!({"event":"sdk_parity_verified","verification_us":elapsed_us(parity),"identity":identity,"observation":sdk,"basePredictionKV":prediction,"scope":"same-reference full native load/base prediction parity; SDK omits resident engine metadata; effectiveness unmeasured"}))?;
        work(self, &identity, &profile)?;
        let mut state_parameter = specifier(&identity);
        state_parameter["throwIfNotFound"] = json!(true);
        let freshness = Instant::now();
        let state = self.rpc(
            "getInstanceProcessingState",
            Some(state_parameter),
            READ_SECONDS,
        )?;
        if !idle(&state) {
            return Err(Error::State);
        }
        self.exact(&identity, &profile)?; // Immediately recheck reference and all40 before identifier-only unload.
        let verification_us = elapsed_us(freshness);
        disk(root)?;
        let unload = Instant::now();
        self.journal.record(json!({"event":"unload_intent","verification_us":verification_us,"identity":identity,"processing_state":state,"authority":"operator exclusive-use assumption; identifier TOCTOU remains"}))?;
        if freshness.elapsed() > Duration::from_secs(1) {
            return Err(Error::Expired);
        }
        if epoch()? >= self.expires {
            return Err(Error::Expired);
        }
        self.rpc(
            "unloadModel",
            Some(json!({"identifier":identifier})),
            UNLOAD_SECONDS,
        )?;
        self.journal.record(json!({"event":"unload_acknowledged","identity":identity,"unload_us":elapsed_us(unload)}))?;
        let check = Instant::now();
        self.empty()?;
        self.journal
            .record(json!({"event":"unloaded_verified_empty","verification_us":elapsed_us(check),"identity":identity}))?;
        Ok(
            json!({"role":p["role"],"info":identity,"loadKV":load,"basePredictionKV":prediction,"processing_state":state,"rust_exact40":true,"unloaded_and_empty":true,"sdk_parity":"PASS"}),
        )
    }
}
pub(crate) type OwnedWork<'a> =
    dyn FnMut(&mut Run<'_>, &Value, &ValidatedProfile) -> Result<(), Error> + 'a;
impl Run<'_> {
    pub(crate) fn inspect_owned_idle(
        &mut self,
        identity: &Value,
        profile: &ValidatedProfile,
    ) -> Result<(), Error> {
        let freshness = Instant::now();
        let mut parameter = specifier(identity);
        parameter["throwIfNotFound"] = json!(true);
        let state = self.rpc("getInstanceProcessingState", Some(parameter), READ_SECONDS)?;
        if !idle(&state) {
            return Err(Error::State);
        }
        self.exact(identity, profile)?;
        self.journal.record(json!({"event":"idle_verified","identity":identity,"verification_us":elapsed_us(freshness)}))?;
        if freshness.elapsed() > Duration::from_secs(1) || epoch()? >= self.expires {
            return Err(Error::Expired);
        }
        Ok(())
    }
    /// One read-only observation; never grants idle, ownership or cancellation authority.
    pub(crate) fn cancellation_snapshot(
        &mut self,
        identity: &Value,
        profile: &ValidatedProfile,
    ) -> Result<Value, Error> {
        self.exact(identity, profile)?;
        let mut parameter = specifier(identity);
        parameter["throwIfNotFound"] = json!(true);
        let state = self.rpc("getInstanceProcessingState", Some(parameter), READ_SECONDS)?;
        Ok(
            json!({"event":"post_cancel_snapshot","same_identity_full40":true,"candidate_idle_only":idle(&state),"cancellation_correlation":"UNSUPPORTED","release_authority":false}),
        )
    }
    pub(crate) fn remaining(&self) -> Duration {
        self.total.saturating_duration_since(Instant::now())
    }
    #[cfg(test)]
    pub(crate) fn test_journal(&mut self, file: Option<std::fs::File>) {
        self.journal.0.lock().unwrap().file = file;
    }
    pub(crate) fn safe_event(&mut self, event: Value) -> Result<(), Error> {
        self.journal.record(event)
    }
}
/// Uses the same lifecycle/parser and current native session as R02. Callback errors
/// prevent cleanup; no automatic retry, reconnect, reset or persisted ownership.
pub(crate) fn developer_scope(
    m: &Value,
    root: &Path,
    work: &mut OwnedWork<'_>,
) -> Result<Value, Error> {
    owned_scope(m, root, &[m["profile"].clone()], 600, work)
}
pub(crate) fn owned_scope(
    m: &Value,
    root: &Path,
    profiles: &[Value],
    seconds: u64,
    work: &mut OwnedWork<'_>,
) -> Result<Value, Error> {
    disk(root)?;
    observer::disk(root, &m["observer"])?;
    let parent = root.join("local/r03-executor");
    std::fs::create_dir_all(&parent).map_err(|_| Error::State)?;
    let directory = parent.join(m["run_uuid"].as_str().ok_or(Error::State)?);
    std::fs::create_dir(&directory).map_err(|_| Error::State)?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join("journal.jsonl"))
        .map_err(|_| Error::State)?;
    let batch = m["schema"] == crate::qualification_batch::SCHEMA;
    let mut journal = Journal::new(Some(file), batch);
    if batch {
        journal.record(crate::qualification_batch::start_event(m))?;
    } else {
        journal.record(json!({"event":"approved_run_start","schema":m["schema"],"run_uuid":m["run_uuid"],"model_key":m["model_key"],"profile":m["profile"],"observer":m["observer"],"limits":m["limits"]}))?;
    }
    let total = Instant::now() + Duration::from_secs(seconds);
    let result = (|| {
        observer::preflight(
            root,
            &m["observer"],
            &directory.join("sdk-preflight.json"),
            total.min(Instant::now() + Duration::from_secs(observer::SECONDS)),
        )?;
        let mut observation_sequence = 0;
        let mut observe = |_: &Value| {
            observation_sequence += 1;
            observer::observe(
                root,
                &m["observer"],
                &directory.join(format!("sdk-{observation_sequence}.json")),
                total,
            )
        };
        let mut client = Client::connect(
            "127.0.0.1:1234".parse().expect("constant"),
            ENDPOINT,
            Duration::from_secs(READ_SECONDS),
        )?;
        let mut run = Run {
            client: &mut client,
            total,
            journal: &mut journal,
            expires: m["expires_unix"].as_u64().ok_or(Error::State)?,
            observation: &m["observer"],
            observe: &mut observe,
        };
        let mut results = Vec::new();
        for profile in profiles {
            if batch {
                crate::qualification_batch::disk(root)?;
            }
            results.push(run.cycle_with(
                m["model_key"].as_str().ok_or(Error::State)?,
                profile,
                root,
                work,
            )?);
        }
        Ok(json!(results))
    })();
    match result {
        Ok(_) => {
            journal.record(json!({"event":"completed","backend_left_running":true}))?;
            Ok(
                json!({"result":"bounded R03 completed; inspect safe scenario verdicts","backend_left_running":true}),
            )
        }
        Err(_) if batch => journal.finish_batch(m, &directory),
        Err(e) => {
            let _ = journal.record(json!({"event":"blocked_uncertain","backend_left_running":true,"recovery":"manual inspection only; no replay or automatic unload; journal is not ownership"}));
            Err(e)
        }
    }
}
fn specifier(v: &Value) -> Value {
    json!({"specifier":{"type":"instanceReference","instanceReference":v["instanceReference"]}})
}
pub(crate) fn valid_identity(v: &Value, model: &str, id: &str) -> bool {
    v["type"] == "llm"
        && v["modelKey"] == model
        && v["identifier"] == id
        && v.get("deviceIdentifier") == Some(&Value::Null)
        && v["instanceReference"]
            .as_str()
            .is_some_and(|s| !s.is_empty() && s.len() <= 4096)
}
fn same(a: &Value, b: &Value) -> bool {
    [
        "type",
        "modelKey",
        "identifier",
        "instanceReference",
        "deviceIdentifier",
    ]
    .iter()
    .all(|k| a.get(*k) == b.get(*k))
}
/// Public mutation entry point is separate from probe; approval is checked before connecting.
/// Any error drops this sole session. No receipts survive, no replay or cleanup occurs.
pub fn execute(manifest: &[u8], receipt: &[u8], token: &str, root: &Path) -> Result<Value, Error> {
    let m = authorize(manifest, receipt, token, epoch()?)?;
    disk(root)?;
    observer::disk(root, &m["observer"])?;
    let parent = root.join("local/r02-executor");
    std::fs::create_dir_all(&parent).map_err(|_| Error::State)?;
    let directory = parent.join(m["run_uuid"].as_str().ok_or(Error::State)?);
    std::fs::create_dir(&directory).map_err(|_| Error::State)?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(directory.join("journal.jsonl"))
        .map_err(|_| Error::State)?;
    let mut journal = Journal::new(Some(file), false);
    journal.record(json!({"event":"approved_run_start","manifest":m,"consent":"operator assertion only; bounded child independently rechecks installed hashes before import"}))?;
    let overall = Instant::now() + Duration::from_secs(TOTAL_SECONDS);
    let preflight_total = overall.min(Instant::now() + Duration::from_secs(observer::SECONDS));
    observer::preflight(
        root,
        &m["observer"],
        &directory.join("sdk-preflight.json"),
        preflight_total,
    )?;
    journal.record(json!({"event":"sdk_preflight_verified","scope":"installed path/hash/version only; no SDK import or backend contact"}))?;
    let mut sequence = 0;
    let observer_total = overall;
    let mut observe = |_: &Value| {
        sequence += 1;
        observer::observe(
            root,
            &m["observer"],
            &directory.join(format!("sdk-{sequence}.json")),
            observer_total,
        )
    };
    let result = execute_at(
        &m,
        root,
        "127.0.0.1:1234".parse().expect("constant"),
        ENDPOINT,
        overall.saturating_duration_since(Instant::now()),
        &mut journal,
        &mut observe,
    );
    match result {
        Ok(value) => {
            journal.record(json!({"event":"completed","result":value}))?;
            Ok(
                json!({"result":"R02 lifecycle/config parity PASS under operator assumptions","profiles_completed":2,"sdk_parity":"PASS","backend_left_running":true,"evidence":"ignored local/r02-executor/<run UUID>/journal.jsonl"}),
            )
        }
        Err(error) => {
            let _=journal.record(json!({"event":"blocked_uncertain","backend_left_running":true,"recovery":"manual inspection only; journal grants no ownership; no retry or automatic cleanup"}));
            Err(error)
        }
    }
}
fn execute_at(
    m: &Value,
    root: &Path,
    address: SocketAddr,
    url: &str,
    timeout: Duration,
    journal: &mut Journal,
    observe: &mut dyn FnMut(&Value) -> Result<Value, Error>,
) -> Result<Value, Error> {
    execute_at_with(
        m,
        root,
        address,
        url,
        timeout,
        journal,
        observe,
        &mut |_, _, _| Ok(()),
    )
}
#[allow(clippy::too_many_arguments)]
fn execute_at_with(
    m: &Value,
    root: &Path,
    address: SocketAddr,
    url: &str,
    timeout: Duration,
    journal: &mut Journal,
    observe: &mut dyn FnMut(&Value) -> Result<Value, Error>,
    work: &mut OwnedWork<'_>,
) -> Result<Value, Error> {
    let total = Instant::now() + timeout;
    let mut client = Client::connect(address, url, Duration::from_secs(READ_SECONDS).min(timeout))?;
    let mut run = Run {
        client: &mut client,
        total,
        journal,
        observation: &m["observer"],
        observe,
        expires: m["expires_unix"].as_u64().ok_or(Error::InvalidResult)?,
    };
    let mut results = Vec::new();
    for p in m["profiles"].as_array().ok_or(Error::InvalidResult)? {
        results.push(run.cycle_with(
            m["model_key"].as_str().ok_or(Error::InvalidResult)?,
            p,
            root,
            work,
        )?);
    }
    Ok(
        json!({"run_uuid":m["run_uuid"],"result":"R02 lifecycle/config parity PASS under operator assumptions","sdk_parity":"PASS","profiles":results,"backend_left_running":true,"authority":"operator exclusive-use assumption only; no native lease or generation proof"}),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{
        net::TcpListener,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        thread,
    };
    use tungstenite::Message;
    const UUID: &str = "12345678-1234-4234-8234-123456789abc";
    fn observation() -> Value {
        observer::configuration(
            std::env::current_exe().unwrap().to_str().unwrap(),
            std::env::current_exe().unwrap().to_str().unwrap(),
            &"a".repeat(64),
            "d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66",
        )
        .unwrap()
    }
    fn manifest() -> Value {
        plan(UUID, "synthetic/model", 2000, &observation()).unwrap()
    }
    fn consent(m: &Value) -> Value {
        json!({"schema":"modelrelay-r02-operator-consent-v1","reviewed_manifest":m,"approval_token":"reviewed-operator-token","operator_cleared_empty":true,"operator_exclusive_use_assumption":true,"accept_identifier_unload_toctou":true,"sdk_source_rechecked":"2.1.0 d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66"})
    }
    #[test]
    fn consent_is_separate_exact_and_bounded() {
        let m = manifest();
        let b = serde_json::to_vec(&m).unwrap();
        let r = serde_json::to_vec(&consent(&m)).unwrap();
        assert!(authorize(&b, &r, "reviewed-operator-token", 1000).is_ok());
        for token in ["", "wrong-operator-token"] {
            assert!(authorize(&b, &r, token, 1000).is_err());
        }
        assert!(authorize(&b, b"{}", "reviewed-operator-token", 1000).is_err());
        assert!(authorize(&b, &r, "reviewed-operator-token", 2000).is_err());
        let mut changed = m.clone();
        changed["model_key"] = json!("other/model");
        assert!(
            authorize(
                &serde_json::to_vec(&changed).unwrap(),
                &r,
                "reviewed-operator-token",
                1000
            )
            .is_err()
        );
        let mut denied = consent(&m);
        denied["operator_exclusive_use_assumption"] = json!(false);
        assert!(
            authorize(
                &b,
                &serde_json::to_vec(&denied).unwrap(),
                "reviewed-operator-token",
                1000
            )
            .is_err()
        );
        let mut altered = m;
        altered["limits"]["load_seconds"] = json!(10);
        assert!(
            authorize(
                &serde_json::to_vec(&altered).unwrap(),
                &r,
                "reviewed-operator-token",
                1000
            )
            .is_err()
        );
    }
    #[test]
    fn idle_snapshot_is_narrow_and_not_queue_only() {
        assert!(idle(&json!({"status":"idle","queued":0})));
        for v in [
            json!({"status":"generating","queued":0}),
            json!({"status":"unknown","queued":0}),
            json!({"status":"idle","queued":1}),
            json!({"status":"idle","queued":-1}),
            json!({"status":"idle","queued":0.5}),
            json!({"status":"idle","queued":0,"extra":true}),
        ] {
            assert!(!idle(&v));
        }
    }
    #[test]
    fn journal_write_failure_and_bound_stop_progress() {
        let file =
            std::fs::File::open(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
        let journal = Journal::new(Some(file), false);
        assert!(journal.record(json!({"event":"test"})).is_err());
        let bounded = Journal::default();
        bounded.0.lock().unwrap().bytes = 16 * crate::MAX_MESSAGE_BYTES;
        assert!(bounded.record(json!({"event":"test"})).is_err());
    }
    #[test]
    fn http_journal_failure_latches_across_writers_and_blocks_unload() {
        let (result, unloads, loads) = mock_work(
            0,
            &mut |run, _, _| {
                let sink = run.event_sink("initial_architect");
                run.test_journal(Some(
                    std::fs::File::open(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"))
                        .unwrap(),
                ));
                assert!(!sink("request_admitted", 1, 0));
                run.test_journal(None);
                assert!(!sink("queue_acquired", 1, 1));
                run.safe_event(json!({"event":"test"}))
            },
            false,
        );
        assert!(result.is_err());
        assert_eq!((loads, unloads), (1, 0));
    }
    fn prediction_fixture() -> Value {
        json!({"fields":(0..9).map(|n|json!({"key":format!("prediction.{n}"),"value":n})).collect::<Vec<_>>()})
    }
    fn mock(fault: u8) -> (Result<Value, Error>, usize, usize) {
        mock_work(fault, &mut |_, _, _| Ok(()), false)
    }
    fn mock_work(
        fault: u8,
        work: &mut OwnedWork<'_>,
        developer_only: bool,
    ) -> (Result<Value, Error>, usize, usize) {
        mock_profiles(fault, work, developer_only, None)
    }
    pub(crate) fn mock_profiles(
        fault: u8,
        work: &mut OwnedWork<'_>,
        developer_only: bool,
        batch_data: Option<(&Value, &Path)>,
    ) -> (Result<Value, Error>, usize, usize) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let unloads = Arc::new(AtomicUsize::new(0));
        let loads = Arc::new(AtomicUsize::new(0));
        let u = unloads.clone();
        let l = loads.clone();
        let mut m = plan(
            UUID,
            "synthetic/model",
            epoch().unwrap() + 2000,
            &observation(),
        )
        .unwrap();
        if developer_only {
            m["profiles"] = json!([m["profiles"][1].clone()]);
        }
        let batch = batch_data.is_some();
        let mut journal = Journal::default();
        if let Some((plan, directory)) = batch_data {
            let file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(directory.join("journal.jsonl"))
                .unwrap();
            m["profiles"] = plan["profiles"].clone();
            assert_eq!(m["observer"], plan["observer"]);
            journal = Journal::new(Some(file), true);
            journal
                .record(crate::qualification_batch::start_event(plan))
                .unwrap();
        }
        let server_m = m.clone();
        let server = thread::spawn(move || {
            let (tcp, _) = listener.accept().unwrap();
            tcp.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut ws = tungstenite::accept(tcp).unwrap();
            let Message::Text(auth) = ws.read().unwrap() else {
                panic!()
            };
            let a: Value = serde_json::from_str(&auth).unwrap();
            assert_eq!(a["authVersion"], 1);
            ws.send(Message::text(json!({"success":true}).to_string()))
                .unwrap();
            let mut resident = None;
            let mut native = json!(null);
            let mut count = 0;
            let mut previous = None;
            let mut inspections = 0;
            while let Ok(Message::Text(text)) = ws.read() {
                let request: Value = serde_json::from_str(&text).unwrap();
                let id = request
                    .get("callId")
                    .or(request.get("channelId"))
                    .unwrap()
                    .as_u64()
                    .unwrap();
                assert!(previous.is_none_or(|p| id > p));
                previous = Some(id);
                let endpoint = request["endpoint"].as_str().unwrap();
                if endpoint == "loadModel" {
                    l.fetch_add(1, Ordering::SeqCst);
                    let p = &server_m["profiles"][count];
                    assert_eq!(
                        request["creationParameter"]["identifier"],
                        p["temporary_identifier"]
                    );
                    assert_eq!(
                        request["creationParameter"]["loadConfigStack"]["layers"][0]["config"],
                        p["native_40_fields"]
                    );
                    assert_eq!(
                        p["native_40_fields"]["fields"].as_array().unwrap().len(),
                        40
                    );
                    native = p["native_40_fields"].clone();
                    let info = json!({"type":"llm","identifier":p["temporary_identifier"],"modelKey":"synthetic/model","instanceReference":format!("ref-{count}"),"deviceIdentifier":null});
                    resident = Some(info.clone());
                    count += 1;
                    inspections = 0;
                    for message in [
                        json!({"type":"resolved","info":{"modelKey":"synthetic/model"}}),
                        json!({"type":"progress","progress":0.5}),
                        json!({"type":"success","info":info}),
                    ] {
                        ws.send(Message::text(
                            json!({"type":"channelSend","channelId":id,"message":message})
                                .to_string(),
                        ))
                        .unwrap();
                    }
                    if fault == 5 {
                        break;
                    }
                    if fault == 6 {
                        thread::sleep(Duration::from_millis(150));
                        break;
                    }
                    ws.send(Message::text(
                        json!({"type":"channelClose","channelId":id}).to_string(),
                    ))
                    .unwrap();
                    continue;
                }
                let result = match endpoint {
                    "listLoaded" => {
                        if fault == 7 && count == 0 {
                            json!([{"external":true}])
                        } else if let Some(ref i) = resident {
                            if fault == 14 && count == 3 && inspections >= 3 {
                                break;
                            } else if fault == 2 {
                                json!([i, i])
                            } else if fault == 3 && inspections > 0 {
                                let mut changed = i.clone();
                                changed["instanceReference"] = json!("replacement-ref");
                                json!([changed])
                            } else {
                                json!([i])
                            }
                        } else {
                            json!([])
                        }
                    }
                    "getLoadConfig" => {
                        inspections += 1;
                        if fault == 8 {
                            let mut bad = native.clone();
                            bad["fields"]
                                .as_array_mut()
                                .unwrap()
                                .push(json!({"key":"unknown.hardware","value":true}));
                            bad
                        } else if fault == 4 {
                            let mut bad = native.clone();
                            bad["fields"][0]["value"] = json!("drift");
                            bad
                        } else {
                            native.clone()
                        }
                    }
                    "getBasePredictionConfig" => {
                        let mut p = prediction_fixture();
                        if fault == 12 && inspections > 1 {
                            p["fields"][0]["value"] = json!("drift");
                        }
                        p
                    }
                    "getInstanceProcessingState" => {
                        assert_eq!(request["parameter"]["throwIfNotFound"], true);
                        assert_eq!(
                            request["parameter"]["specifier"]["instanceReference"],
                            resident.as_ref().unwrap()["instanceReference"]
                        );
                        json!({"status":if fault==1 {"generating"}else{"idle"},"queued":0})
                    }
                    "unloadModel" => {
                        u.fetch_add(1, Ordering::SeqCst);
                        assert!(inspections >= 2);
                        assert_eq!(
                            request["parameter"]["identifier"],
                            resident.as_ref().unwrap()["identifier"]
                        );
                        resident = None;
                        ws.send(Message::text(
                            json!({"type":"rpcResult","callId":id}).to_string(),
                        ))
                        .unwrap();
                        continue;
                    }
                    _ => panic!("unsupported endpoint"),
                };
                if ws
                    .send(Message::text(
                        json!({"type":"rpcResult","callId":id,"result":result}).to_string(),
                    ))
                    .is_err()
                {
                    break;
                }
            }
        });
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut observe = |identity: &Value| {
            if fault == 10 {
                return Err(Error::Expired);
            }
            if fault == 11 {
                return Err(Error::Malformed);
            }
            let p = m["profiles"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["temporary_identifier"] == identity["identifier"])
                .unwrap();
            Ok(
                json!({"schema":"modelrelay-r02-sdk-observation-v1","sdkVersion":"2.1.0","sdkSHA256":m["observer"]["sdk_sha256"],"nodeSHA256":m["observer"]["node_sha256"],"info":identity,"afterInfo":if fault == 9 {json!({"instanceReference":"wrong"})} else {identity.clone()},"loadKV":if fault == 13 {json!({"fields":[]})} else {p["native_40_fields"].clone()},"basePredictionKV":prediction_fixture()}),
            )
        };
        let result = execute_at_with(
            &m,
            &root,
            addr,
            &format!("ws://{addr}/llm"),
            Duration::from_millis(if fault == 6 {
                70
            } else if batch {
                10000
            } else {
                1800
            }),
            &mut journal,
            &mut observe,
            work,
        );
        if let Some((plan, directory)) = batch_data {
            assert!(result.is_err()); // Even the intentional disconnect forbids cleanup.
            let finished = journal.finish_batch(plan, directory);
            assert!(journal.record(json!({"event":"late"})).is_err());
            server.join().unwrap();
            return (
                finished,
                unloads.load(Ordering::SeqCst),
                loads.load(Ordering::SeqCst),
            );
        }
        server.join().unwrap();
        (
            result,
            unloads.load(Ordering::SeqCst),
            loads.load(Ordering::SeqCst),
        )
    }
    #[test]
    fn owned_developer_actual_http_sequence_and_fixture_followup() {
        actual_http_sequence(false);
    }
    #[test]
    fn owned_developer_focused_actual_two_http_requests_and_fixture_followup() {
        actual_http_sequence(true);
    }
    fn actual_http_sequence(focused: bool) {
        let mut count = 0;
        let mut work = |run: &mut Run<'_>, identity: &Value, profile: &ValidatedProfile| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let (listener,backend,server) = rt.block_on(async {
                use bytes::Bytes;
                use http_body_util::{BodyExt,Full};
                use hyper::{Response,service::service_fn};
                use hyper_util::rt::TokioIo;
                let backend = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let address = backend.local_addr().unwrap();
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let expected = identity["identifier"].clone();
                let server = tokio::spawn(async move {
                    for index in (if focused {3}else{0})..5 {
                        let (socket,_) = backend.accept().await.unwrap();
                        let expected = expected.clone();
                        let service=service_fn(move |request: hyper::Request<hyper::body::Incoming>| {
                            let expected=expected.clone();
                            async move {
                                let body=request.into_body().collect().await.unwrap().to_bytes();
                                let value:Value=serde_json::from_slice(&body).unwrap();
                                assert_eq!(value["model"],expected);
                                assert_eq!(value["reasoning_effort"], "high");
                                if index >= 3 { assert_eq!(value["messages"][0]["content"], "Call fixture_echo exactly once with value fixture. Do not call another function. After receiving the fixture result, reply with the single word fixture and nothing else."); }
                                if index == 4 { assert_eq!(value["messages"][1], json!({"role":"assistant","content":null,"tool_calls":[{"id":"fixture-call-id","type":"function","function":{"name":"fixture_echo","arguments":"{\"value\":\"fixture\"}"}}]})); }

                                assert_eq!(value["max_tokens"],if index==3 {512}else{256});
                                let response = if index==2 {
                                    "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"PRIVATE_REASONING_SENTINEL\"},\"finish_reason\":null}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"total_tokens\":8,\"completion_tokens\":8}}\n\ndata: [DONE]\n\n".to_string()
                                } else if index==3 {
                                    assert_eq!(value["tool_choice"], "required");
                                    assert_eq!(value["tools"].as_array().unwrap().len(), 1);
                                    assert_eq!(value["tools"][0]["function"]["name"], "fixture_echo");
                                    json!({"choices":[{"message":{"role":"assistant","content":null,"tool_calls":[{"id":"fixture-call-id","type":"function","function":{"name":"fixture_echo","arguments":"{\"value\":\"fixture\"}"}}]},"finish_reason":"tool_calls"}],"usage":{"total_tokens":8,"completion_tokens":8}}).to_string()
                                } else {
                                    if index==4 {assert_eq!(value["messages"][2]["tool_call_id"],"fixture-call-id");assert_eq!(value["messages"][2]["content"],"fixture");}
                                    json!({"choices":[{"message":{"role":"assistant","content":"fixture","tool_calls":if index==0 {Value::Null}else{json!([])}},"finish_reason":"stop"}],"usage":{"total_tokens":8,"completion_tokens":8}}).to_string()
                                };
                                Ok::<_,std::convert::Infallible>(Response::new(Full::new(Bytes::from(response))))
                            }
                        });
                        hyper::server::conn::http1::Builder::new().keep_alive(false).serve_connection(TokioIo::new(socket),service).await.unwrap();
                    }
                });
                (listener,address,server)
            });
            let journal_path = std::env::temp_dir().join(format!(
                "modelrelay-r03-diagnostics-{}-{focused}.jsonl",
                std::process::id()
            ));
            run.test_journal(Some(std::fs::File::create(&journal_path).unwrap()));
            let result = crate::r03_harness::infer(
                run,
                identity,
                profile,
                listener,
                backend,
                &rt,
                if focused {
                    crate::r03_harness::ExperimentMode::ToolFollowup
                } else {
                    crate::r03_harness::ExperimentMode::FullFive
                },
            );
            run.test_journal(None);
            let journal_text = std::fs::read_to_string(&journal_path).unwrap();
            std::fs::remove_file(&journal_path).unwrap();
            let events: Vec<Value> = journal_text
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            let verdicts: Vec<_> = events
                .iter()
                .filter(|v| v["event"] == "scenario_verdict")
                .collect();
            assert_eq!(verdicts.len(), if focused { 2 } else { 5 });
            if !focused {
                assert_eq!(verdicts[0]["diagnostics"]["tool_calls_shape"], "null");
                assert_eq!(
                    verdicts[1]["diagnostics"]["tool_calls_shape"],
                    "empty_array"
                );
                assert_eq!(
                    verdicts[4]["diagnostics"]["tool_calls_shape"],
                    "empty_array"
                );
            }
            assert_eq!(
                verdicts.last().unwrap()["diagnostics"]["tool_calls_shape"],
                "empty_array"
            );
            for (index, verdict) in verdicts.iter().enumerate() {
                assert_eq!(verdict["request"], index + 1);
            }
            assert!(
                verdicts
                    .iter()
                    .all(|v| v["diagnostics"]["version"] == "safe-diagnostics-v2")
            );
            assert!(!journal_text.contains("PRIVATE_REASONING_SENTINEL"));
            assert!(!journal_text.contains("fixture-call-id"));
            if result.is_ok() {
                rt.block_on(server).unwrap();
            } else {
                server.abort();
            }
            let summary = result?;
            assert_eq!(summary["requests_sent"], if focused { 2 } else { 5 });
            assert_eq!(summary["scenarios_passed"], if focused { 2 } else { 5 });
            count += 1;
            Ok(())
        };
        let (result, unloads, loads) = mock_work(0, &mut work, true);
        result.unwrap();
        assert_eq!((unloads, loads, count), (1, 1, 1));
    }
    #[test]
    fn focused_http_negative_contract_and_control_fail_closed() {
        for fault in 0..12 {
            let requests = Arc::new(AtomicUsize::new(0));
            let observed = requests.clone();
            let mut work = |run: &mut Run<'_>, identity: &Value, profile: &ValidatedProfile| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                let observed = observed.clone();
                let (listener, backend, server) = rt.block_on(async {
                    use bytes::Bytes;
                    use http_body_util::Full;
                    use hyper::{Response, service::service_fn};
                    use hyper_util::rt::TokioIo;
                    let backend = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                    let address = backend.local_addr().unwrap();
                    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                    let server = tokio::spawn(async move {
                        for index in 0..2 {
                            let (socket, _) = backend.accept().await.unwrap();
                            observed.fetch_add(1, Ordering::SeqCst);
                            let service = service_fn(move |_| async move {
                                let mut response = if index == 0 {
                                    json!({"choices":[{"message":{"role":"assistant","content":null,"tool_calls":[{"id":"fixture-call-id","type":"function","function":{"name":"fixture_echo","arguments":"{\"value\":\"fixture\"}"}}]},"finish_reason":"tool_calls"}],"usage":{"completion_tokens":8}})
                                } else {
                                    json!({"choices":[{"message":{"role":"assistant","content":"fixture","tool_calls":[]},"finish_reason":"stop"}],"usage":{"completion_tokens":8}})
                                };
                                if index == 0 {
                                    match fault {
                                        0 => response["choices"][0]["message"]["tool_calls"][0]["id"] = json!(""),
                                        1 => response["choices"][0]["message"]["tool_calls"][0]["function"]["name"] = json!("wrong"),
                                        2 => response["choices"][0]["message"]["tool_calls"][0]["function"]["arguments"] = json!("{\"value\":\"wrong\"}"),
                                        10 => { response.as_object_mut().unwrap().remove("usage"); },
                                        11 => response["usage"]["completion_tokens"] = json!(513),
                                        _ => (),
                                    }
                                } else {
                                    match fault {
                                        3 => response["choices"][0]["message"]["content"] = json!("fixture extra"),
                                        4 => { response["choices"][0]["message"].as_object_mut().unwrap().remove("content"); },
                                        5 => { response.as_object_mut().unwrap().remove("usage"); },
                                        6 => response["choices"][0]["message"]["tool_calls"] = json!([{}]),
                                        7 => response["usage"]["completion_tokens"] = json!(257),
                                        _ => (),
                                    }
                                }
                                let mut http = Response::new(Full::new(Bytes::from(response.to_string())));
                                if fault == 8 { *http.status_mut() = hyper::StatusCode::BAD_REQUEST; }
                                Ok::<_, std::convert::Infallible>(http)
                            });
                            hyper::server::conn::http1::Builder::new().keep_alive(false).serve_connection(TokioIo::new(socket), service).await.unwrap();
                        }
                    });
                    (listener, address, server)
                });
                let result = crate::r03_harness::infer(
                    run,
                    identity,
                    profile,
                    listener,
                    backend,
                    &rt,
                    crate::r03_harness::ExperimentMode::ToolFollowup,
                );
                server.abort();
                if !(8..10).contains(&fault) {
                    let summary = result?;
                    assert_eq!(summary["verdict"], "PARTIAL");
                    assert_eq!(
                        summary["requests_sent"],
                        if !(3..10).contains(&fault) { 1 } else { 2 }
                    );
                    assert_eq!(summary["scenarios_planned"], 2);
                    Ok(())
                } else {
                    result.map(|_| ())
                }
            };
            let (result, unloads, loads) =
                mock_work(if fault == 9 { 1 } else { 0 }, &mut work, true);
            assert_eq!(loads, 1);
            if fault == 8 || fault == 9 {
                assert!(result.is_err());
                assert_eq!(unloads, 0);
            } else {
                result.unwrap();
                assert_eq!(unloads, 1);
            }
            assert_eq!(
                requests.load(Ordering::SeqCst),
                if fault == 9 {
                    0
                } else if fault < 3 || fault == 8 || fault >= 10 {
                    1
                } else {
                    2
                }
            );
        }
    }
    #[test]
    fn owned_developer_http_error_journals_safe_diagnosis_before_block() {
        let mut count = 0;
        let mut work = |run: &mut Run<'_>, identity: &Value, profile: &ValidatedProfile| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let (listener,backend,server) = rt.block_on(async {
                use bytes::Bytes;
                use http_body_util::{BodyExt,Full};
                use hyper::{Response,service::service_fn};
                use hyper_util::rt::TokioIo;
                let backend = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let address = backend.local_addr().unwrap();
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
                let expected = identity["identifier"].clone();
                let server = tokio::spawn(async move {
                    for index in 0..4 {
                        let (socket,_) = backend.accept().await.unwrap();
                        let expected = expected.clone();
                        let service=service_fn(move |request: hyper::Request<hyper::body::Incoming>| {
                            let expected=expected.clone();
                            async move {
                                let body=request.into_body().collect().await.unwrap().to_bytes();
                                let value:Value=serde_json::from_slice(&body).unwrap();
                                assert_eq!(value["model"],expected);
                                assert_eq!(value["max_tokens"],if index==3 {512}else{256});
                                let response = if index==2 {
                                    "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"PRIVATE_REASONING_SENTINEL\"},\"finish_reason\":null}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"total_tokens\":8,\"completion_tokens\":8}}\n\ndata: [DONE]\n\n".to_string()
                                } else if index==3 {
                                    json!({"choices":[{"message":{"role":"assistant","content":null,"tool_calls":[{"id":"fixture-call-id","type":"function","function":{"name":"fixture_echo","arguments":"{\"value\":\"fixture\"}"}}]},"finish_reason":"tool_calls"}],"usage":{"total_tokens":8,"completion_tokens":8}}).to_string()
                                } else {
                                    if index==4 {assert_eq!(value["messages"][2]["tool_call_id"],"fixture-call-id");assert_eq!(value["messages"][2]["content"],"fixture");}
                                    json!({"choices":[{"message":{"role":"assistant","content":"fixture"},"finish_reason":"stop"}],"usage":{"total_tokens":8,"completion_tokens":8}}).to_string()
                                };
                                let mut response = if index==3 {Response::new(Full::new(Bytes::from(r#"{"error":{"code":"PRIVATE_ERROR_SENTINEL","message":"PRIVATE_ERROR_SENTINEL tool_choice"}}"#)))}else{Response::new(Full::new(Bytes::from(response)))};
                                if index==3 {*response.status_mut()=hyper::StatusCode::BAD_REQUEST;}
                                Ok::<_,std::convert::Infallible>(response)
                            }
                        });
                        hyper::server::conn::http1::Builder::new().keep_alive(false).serve_connection(TokioIo::new(socket),service).await.unwrap();
                    }
                });
                (listener,address,server)
            });
            let journal_path = std::env::temp_dir().join(format!(
                "modelrelay-r03-error-diagnostics-{}.jsonl",
                std::process::id()
            ));
            run.test_journal(Some(std::fs::File::create(&journal_path).unwrap()));
            let result = crate::r03_harness::infer(
                run,
                identity,
                profile,
                listener,
                backend,
                &rt,
                crate::r03_harness::ExperimentMode::FullFive,
            );
            run.test_journal(None);
            let journal_text = std::fs::read_to_string(&journal_path).unwrap();
            std::fs::remove_file(&journal_path).unwrap();
            let events: Vec<Value> = journal_text
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            let verdicts: Vec<_> = events
                .iter()
                .filter(|v| v["event"] == "scenario_verdict")
                .collect();
            assert_eq!(verdicts.len(), 4);
            assert_eq!(verdicts[3]["status"], 400);
            assert_eq!(
                verdicts[3]["diagnostics"]["http_error_class"],
                "unrecognized_json_error"
            );
            assert_eq!(
                verdicts[3]["diagnostics"]["message_hints_only"]["references_tool_choice"],
                true
            );
            assert!(!journal_text.contains("PRIVATE_ERROR_SENTINEL"));
            assert!(
                verdicts
                    .iter()
                    .all(|v| v["diagnostics"]["version"] == "safe-diagnostics-v2")
            );
            assert!(!journal_text.contains("PRIVATE_REASONING_SENTINEL"));
            assert!(!journal_text.contains("fixture-call-id"));
            if result.is_ok() {
                rt.block_on(server).unwrap();
            } else {
                server.abort();
            }
            assert!(result.is_err());
            count += 1;
            result.map(|_| ())
        };
        let (result, unloads, loads) = mock_work(0, &mut work, true);
        assert!(result.is_err());
        assert_eq!((unloads, loads, count), (0, 1, 1));
    }
    #[test]
    fn cancelled_http_owned_work_keeps_native_model_resident() {
        let (result, unloads, loads) = mock_work(
            0,
            &mut |_, _, _| {
                let measured = crate::r03_cancellation::offline_fixture(false);
                assert_eq!(measured["p04_fail_closed"], true);
                Err(Error::State)
            },
            true,
        );
        assert!(result.is_err());
        assert_eq!((unloads, loads), (0, 1));
    }
    #[test]
    fn owned_work_error_never_unloads_or_continues() {
        let (result, unloads, loads) = mock_work(0, &mut |_, _, _| Err(Error::State), true);
        assert!(result.is_err());
        assert_eq!((unloads, loads), (0, 1));
    }
    #[test]
    fn authenticated_both_profile_cycle_exact40_and_sdk_parity() {
        let (r, u, l) = mock(0);
        let r = r.unwrap();
        assert_eq!((u, l), (2, 2));
        assert_eq!(r["sdk_parity"], "PASS");
        assert_eq!(r["profiles"].as_array().unwrap().len(), 2);
    }
    #[test]
    fn uncertainty_never_replays_or_cleans_up() {
        for f in 1..=13 {
            let (r, u, l) = mock(f);
            assert!(r.is_err(), "fault {f}");
            assert_eq!(u, 0, "fault {f}");
            assert_eq!(l, if f == 7 { 0 } else { 1 });
        }
    }
}

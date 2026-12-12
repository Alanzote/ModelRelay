//! Bounded developer qualification batch; no product scheduling or recovery authority.
use crate::{
    Error, profile::ValidatedProfile, r02_executor as lifecycle, r03_cancellation as cancel,
    r03_harness as normal,
};
use modelrelay_http_transport_spike::{Binding, GateState, Sessions, Transport};
use serde_json::{Value, json};
use std::{collections::BTreeMap, net::SocketAddr, path::Path, sync::Arc, time::Duration};
use tokio::net::TcpListener;
#[path = "batch_report.rs"]
mod batch_report;
pub(crate) use batch_report::{report, write_result};
pub(crate) const SCHEMA: &str = "modelrelay-qualification-batch-v2";
const TOTAL: u64 = 1200;
const A_ROUTE: &str = "modelrelay-batch-architect";
const D_ROUTE: &str = "modelrelay-r03-developer";
fn sources() -> Value {
    json!({"batch":include_str!("qualification_batch.rs"),"report":include_str!("batch_report.rs"),"lifecycle":include_str!("r02_executor.rs"),
        "normal":include_str!("r03_harness.rs"),"cancellation":include_str!("r03_cancellation.rs"),
        "transport":include_str!("../../http-transport/src/lib.rs"),"lock":include_str!("../Cargo.lock"),
        "observer":include_str!("r02_observer.rs"),"profile":include_str!("profile.rs"),"protocol":include_str!("lib.rs"),
        "native_transport":include_str!("transport.rs"),"review":include_str!("review_manifest.rs"),
        "binary":include_str!("bin/qualification-batch.rs"),
        "cargo":include_str!("../Cargo.toml"),"http_cargo":include_str!("../../http-transport/Cargo.toml"),"http_lock":include_str!("../../http-transport/Cargo.lock")})
}
pub(crate) fn start_event(m: &Value) -> Value {
    json!({"event":"approved_batch_start","schema":m["schema"],"run_uuid":m["run_uuid"],"model_key":m["model_key"],"limits":m["limits"],"observer_identity":{"sdk_sha256":m["observer"]["sdk_sha256"],"node_sha256":m["observer"]["node_sha256"],"sdk_version":m["observer"]["sdk_version"]}})
}
pub(crate) fn disk(root: &Path) -> Result<(), Error> {
    let paths = [
        (
            "batch",
            "spikes/lmstudio-readonly/src/qualification_batch.rs",
        ),
        ("report", "spikes/lmstudio-readonly/src/batch_report.rs"),
        ("lifecycle", "spikes/lmstudio-readonly/src/r02_executor.rs"),
        ("normal", "spikes/lmstudio-readonly/src/r03_harness.rs"),
        (
            "cancellation",
            "spikes/lmstudio-readonly/src/r03_cancellation.rs",
        ),
        ("transport", "spikes/http-transport/src/lib.rs"),
        ("lock", "spikes/lmstudio-readonly/Cargo.lock"),
        ("observer", "spikes/lmstudio-readonly/src/r02_observer.rs"),
        ("profile", "spikes/lmstudio-readonly/src/profile.rs"),
        ("protocol", "spikes/lmstudio-readonly/src/lib.rs"),
        (
            "native_transport",
            "spikes/lmstudio-readonly/src/transport.rs",
        ),
        ("review", "spikes/lmstudio-readonly/src/review_manifest.rs"),
        (
            "binary",
            "spikes/lmstudio-readonly/src/bin/qualification-batch.rs",
        ),
        ("cargo", "spikes/lmstudio-readonly/Cargo.toml"),
        ("http_cargo", "spikes/http-transport/Cargo.toml"),
        ("http_lock", "spikes/http-transport/Cargo.lock"),
    ];
    let expected = sources();
    for (key, path) in paths {
        if std::fs::read(root.join(path)).map_err(|_| Error::State)?
            != expected[key].as_str().ok_or(Error::State)?.as_bytes()
        {
            return Err(Error::InvalidResult);
        }
    }
    Ok(())
}
fn a_request() -> Value {
    let mut value = normal::requests()["proxy_nonstream"].clone();
    value["model"] = json!(A_ROUTE);
    value
}
/// Pure generation. Source bytes, full profiles, exact synthetic requests and limits are fixed.
pub fn plan(run: &str, model: &str, expires: u64, observation: &Value) -> Result<Value, Error> {
    let base = lifecycle::plan(run, model, expires, observation)?;
    let mut profiles = vec![
        base["profiles"][0].clone(),
        base["profiles"][1].clone(),
        base["profiles"][0].clone(),
    ];
    for (p, suffix) in
        profiles
            .iter_mut()
            .zip(["architect-initial", "developer", "architect-final"])
    {
        p["temporary_identifier"] = json!(format!("modelrelay-batch-{suffix}-{run}"));
    }
    let mut requests = normal::requests();
    requests
        .as_object_mut()
        .ok_or(Error::State)?
        .remove("direct_baseline");
    Ok(json!({"schema":SCHEMA,"mode":"phased-owned-native-session",
        "run_uuid":run,"model_key":model,"expires_unix":expires,"observer":observation,
        "sources":sources(),"profiles":profiles,"backend_native":"ws://127.0.0.1:1234/llm",
        "backend_http":"127.0.0.1:1234","proxy":"127.0.0.1:1237",
        "requests":{"initial_architect":a_request(),"developer_normal":requests,
            "developer_fifo":normal::requests()["proxy_nonstream"],"developer_queued_cancel":normal::requests()["proxy_nonstream"],
            "final_architect_cancel":cancel::request()},
        "phases":[{"name":"initial_architect","local_max":1,"upstream_max":1},
            {"name":"developer_normal","local_max":4,"upstream_max":4},
            {"name":"developer_fifo","local_max":3,"upstream_max":2},
            {"name":"final_architect_active_disconnect","local_max":1,"upstream_max":1}],
        "limits":{"total_seconds":TOTAL,"max_local_requests":9,"max_upstream_inferences":8,
            "load_seconds":120,"read_seconds":10,"unload_seconds":30,"observer_seconds":10,
            "header_seconds":90,"body_seconds":90,"connection_seconds":190,"barrier_seconds":10,
            "max_request_bytes":16384,"max_response_bytes":1048576,"max_output_tokens":512,"retries":0},
        "expected_metrics":{"startup_loads":1,"true_profile_transitions_target":2,"same_profile_reloads":0,
            "loads":3,"normal_unloads_before_cancel":2,"sdk_observations":3,"queued_cancel_loads":0,"queued_cancel_upstream":0,
            "load_intents":3,"unload_intents":2,"unload_acknowledgements":2,"local_requests":9,"upstream_attempts":8,
            "response_complete":7,"response_interrupted":1,"queue_abandoned":1},
        "route_trace":"A, D, D, D, D, D, D, A; one additional D queued client closes without upstream",
        "admission":"exclusive bound listener retained across phases; no accept tasks during load/unload; finite exact synthetic ingress; same-profile FIFO only",
        "saved_defaults":"unchanged8192; full40 both profiles including8threads; no hardware effectiveness claim",
        "stop_conditions":"any transport/control/config/identity/session/deadline/observer error blocks; no retries or replay; semantic failure stops batch after safe completed exchange",
        "recovery":"no automatic recovery or unload after final inference intent, including completion race; leave backend running and final owned model resident; fresh separately authorized manual recovery only",
        "authority":"explicit operator isolated-window exclusivity and identifier-only unload TOCTOU assumption; native session is not backend epoch; journal not ownership",
        "verdicts":["PASS","FAIL","PARTIAL","BLOCKED","NOT_EXERCISED"],
        "result_scope":"functional and efficiency separately; active HTTP fail-closed only; engine cancellation correlation UNSUPPORTED; full R03 never PASS from this batch"}))
}
pub fn authorize(bytes: &[u8], receipt: &[u8], token: &str, now: u64) -> Result<Value, Error> {
    let m = lifecycle::parse(bytes)?;
    let expires = m["expires_unix"].as_u64().ok_or(Error::State)?;
    if expires <= now || expires - now < TOTAL || expires - now > 3600 {
        return Err(Error::Expired);
    }
    if m != plan(
        m["run_uuid"].as_str().ok_or(Error::State)?,
        m["model_key"].as_str().ok_or(Error::State)?,
        expires,
        &m["observer"],
    )? {
        return Err(Error::InvalidResult);
    }
    if !(16..=128).contains(&token.len())
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
    {
        return Err(Error::State);
    }
    if lifecycle::parse(receipt)?
        != json!({"schema":"modelrelay-qualification-batch-consent-v2","reviewed_manifest":m,"approval_token":token,
        "operator_cleared_empty":true,"operator_exclusive_use_assumption":true,"accept_identifier_unload_toctou":true,
        "experimental_operator_idle_policy":true,"accept_left_resident_no_automatic_cleanup":true,"http_cancellation_correlation_unsupported":true})
    {
        return Err(Error::State);
    }
    Ok(m)
}
fn sessions(
    listener: Arc<TcpListener>,
    backend: SocketAddr,
    identity: &Value,
    profile: &ValidatedProfile,
    route: &str,
    cap: usize,
    sink: lifecycle::EventSink,
) -> Result<(Sessions, Transport, Binding), Error> {
    let binding = Binding {
        profile_fingerprint: crate::profile::fingerprint(profile.native())
            .map_err(|_| Error::State)?,
        backend_generation: rand::random(),
    };
    let transport = Transport::new(
        backend,
        BTreeMap::from([(
            route.into(),
            identity["identifier"].as_str().ok_or(Error::State)?.into(),
        )]),
        2,
    )
    .map_err(|_| Error::State)?
    .bounded_experiment()
    .with_event_sink(sink);
    let s = Sessions::new_shared(
        listener,
        transport.clone(),
        cap,
        BTreeMap::from([(route.into(), binding.clone())]),
    )
    .map_err(|_| Error::State)?;
    Ok((s, transport, binding))
}
fn verify(
    completion: modelrelay_http_transport_spike::Completion,
    run: &mut lifecycle::Run<'_>,
    identity: &Value,
    profile: &ValidatedProfile,
    binding: &Binding,
) -> Result<(), Error> {
    completion
        .experimental_operator_verify(&mut normal::Adapter {
            run,
            identity,
            profile,
            binding: binding.clone(),
        })
        .map_err(|_| Error::State)
}
fn observe(
    run: &mut lifecycle::Run<'_>,
    phase: &str,
    exchange: usize,
    status: u16,
    body: &[u8],
    equal: bool,
) -> Result<(), Error> {
    run.safe_event(json!({"event":"batch_http_observation","phase":phase,"exchange":exchange,"status":status,"bytes":body.len(),"same_exchange_entity_equal":equal,"diagnostics":normal::diagnostics(body,false,256,false,status)}))
}
async fn initial(
    run: &mut lifecycle::Run<'_>,
    identity: &Value,
    profile: &ValidatedProfile,
    listener: Arc<TcpListener>,
    backend: SocketAddr,
) -> Result<Value, Error> {
    run.inspect_owned_idle(identity, profile)?;
    let (sessions, transport, binding) = sessions(
        listener,
        backend,
        identity,
        profile,
        A_ROUTE,
        1,
        run.event_sink("initial_architect"),
    )?;
    run.safe_event(
        json!({"event":"batch_inference_intent","phase":"initial_architect","count":1}),
    )?;
    let (completion, status, body, equal) =
        normal::exchange_observation(&sessions, a_request()).await?;
    observe(run, "initial_architect", 1, status, &body, equal)?;
    let valid = equal && status == 200 && normal::shape(&body, false, 256, false);
    verify(completion, run, identity, profile, &binding)?;
    if !valid || transport.state() != GateState::Ready || transport.queued() != 0 {
        return Err(Error::InvalidResult);
    }
    Ok(json!({"event":"batch_phase_verified","phase":"initial_architect","verdict":"PASS"}))
}
struct Tasks(Vec<tokio::task::AbortHandle>);
impl Tasks {
    fn track<T>(&mut self, h: &tokio::task::JoinHandle<T>) {
        self.0.push(h.abort_handle());
    }
}
impl Drop for Tasks {
    fn drop(&mut self) {
        for h in &self.0 {
            h.abort();
        }
    }
}
async fn queued(transport: &Transport, count: usize) -> Result<(), Error> {
    tokio::time::timeout(Duration::from_secs(10), async {
        while transport.queued() != count {
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| Error::Expired)
}
async fn fifo(
    run: &mut lifecycle::Run<'_>,
    identity: &Value,
    profile: &ValidatedProfile,
    listener: Arc<TcpListener>,
    backend: SocketAddr,
) -> Result<Value, Error> {
    run.inspect_owned_idle(identity, profile)?;
    let (sessions, transport, binding) = sessions(
        listener,
        backend,
        identity,
        profile,
        D_ROUTE,
        3,
        run.event_sink("developer_fifo"),
    )?;
    let sessions = Arc::new(sessions);
    let fixed = normal::requests()["proxy_nonstream"].clone();
    sessions
        .expect_fixed_budget(fixed.clone(), 3)
        .map_err(|_| Error::State)?;
    let addr = sessions.local_addr().map_err(|_| Error::State)?;
    let mut tasks = Tasks(Vec::new());
    run.safe_event(
        json!({"event":"batch_inference_intent","phase":"developer_fifo","upstream_max":2,"local_max":3}),
    )?;
    let s = sessions.clone();
    let first_server = tokio::spawn(async move { s.accept_and_serve().await });
    tasks.track(&first_server);
    let first_client = tokio::spawn(normal::request(addr, fixed.clone()));
    tasks.track(&first_client);
    let first = first_server
        .await
        .map_err(|_| Error::State)?
        .map_err(|_| Error::State)?;
    let (status, body) = first_client.await.map_err(|_| Error::State)??;
    let equal = first.transient_upstream_bytes().map_err(|_| Error::State)? == body;
    observe(run, "developer_fifo", 1, status, &body, equal)?;
    if !equal
        || status != 200
        || !normal::shape(&body, false, 256, false)
        || first.exchange_id() != 1
    {
        return Err(Error::InvalidResult);
    }
    // Known entity completion retains the lease. Native proof is deliberately deferred
    // until two real queued connections are observed and one full close is observed.
    let s = sessions.clone();
    let second_server = tokio::spawn(async move { s.accept_and_serve().await });
    tasks.track(&second_server);
    let second_client = tokio::spawn(normal::request(addr, fixed.clone()));
    tasks.track(&second_client);
    queued(&transport, 1).await?;
    let s = sessions.clone();
    let cancelled_server = tokio::spawn(async move { s.accept_and_serve().await });
    tasks.track(&cancelled_server);
    let cancelled_client = tokio::spawn(normal::request(addr, fixed));
    tasks.track(&cancelled_client);
    queued(&transport, 2).await?;
    cancelled_client.abort();
    let _ = cancelled_client.await;
    if cancelled_server.await.map_err(|_| Error::State)?.is_ok() {
        return Err(Error::State);
    }
    queued(&transport, 1).await?;
    if transport.prepared() != 1 || transport.state() != GateState::AwaitingVerification {
        return Err(Error::State);
    }
    let first_id = first.exchange_id();
    verify(first, run, identity, profile, &binding)?;
    let second = second_server
        .await
        .map_err(|_| Error::State)?
        .map_err(|_| Error::State)?;
    let (status, body) = second_client.await.map_err(|_| Error::State)??;
    let equal = second
        .transient_upstream_bytes()
        .map_err(|_| Error::State)?
        == body;
    observe(run, "developer_fifo", 2, status, &body, equal)?;
    if !equal
        || status != 200
        || !normal::shape(&body, false, 256, false)
        || second.exchange_id() != 2
    {
        return Err(Error::InvalidResult);
    }
    let second_id = second.exchange_id();
    verify(second, run, identity, profile, &binding)?;
    if transport.prepared() != 2 || transport.queued() != 0 || transport.state() != GateState::Ready
    {
        return Err(Error::State);
    }
    Ok(
        json!({"event":"batch_phase_verified","phase":"developer_fifo","verdict":"PASS","fifo_exchange_order":[first_id,second_id]}),
    )
}
struct Batch<'a> {
    runtime: &'a tokio::runtime::Runtime,
    root: &'a Path,
    listener: Arc<TcpListener>,
    backend: SocketAddr,
    phase: usize,
    terminal_expected: bool,
}
impl Batch<'_> {
    fn work(
        &mut self,
        run: &mut lifecycle::Run<'_>,
        identity: &Value,
        profile: &ValidatedProfile,
    ) -> Result<(), Error> {
        disk(self.root)?;
        let current = self.phase;
        self.phase += 1;
        match current {
            0 => {
                let v = self
                    .runtime
                    .block_on(async {
                        tokio::time::timeout(
                            run.remaining(),
                            initial(run, identity, profile, self.listener.clone(), self.backend),
                        )
                        .await
                    })
                    .map_err(|_| Error::Expired)??;
                run.safe_event(v)?;
                disk(self.root)?;
                Ok(())
            }
            1 => {
                let v = normal::infer_shared(
                    run,
                    identity,
                    profile,
                    self.listener.clone(),
                    self.backend,
                    self.runtime,
                    normal::ExperimentMode::ProxyFour,
                )?;
                if v["scenarios_passed"] != 4 {
                    return Err(Error::InvalidResult);
                }
                let v = self
                    .runtime
                    .block_on(async {
                        tokio::time::timeout(
                            run.remaining(),
                            fifo(run, identity, profile, self.listener.clone(), self.backend),
                        )
                        .await
                    })
                    .map_err(|_| Error::Expired)??;
                run.safe_event(v)?;
                disk(self.root)?;
                Ok(())
            }
            2 => {
                run.inspect_owned_idle(identity, profile)?;
                let identifier = identity["identifier"].as_str().ok_or(Error::State)?;
                let fingerprint =
                    crate::profile::fingerprint(profile.native()).map_err(|_| Error::State)?;
                run.safe_event(json!({"event":"batch_inference_intent","phase":"final_architect_active_disconnect","count":1}))?;
                let v = self
                    .runtime
                    .block_on(async {
                        tokio::time::timeout(
                            run.remaining(),
                            cancel::exercise_shared(
                                self.listener.clone(),
                                self.backend,
                                identifier,
                                fingerprint,
                                Some(run.event_sink("final_architect_active_disconnect")),
                            ),
                        )
                        .await
                    })
                    .map_err(|_| Error::Expired)??;
                run.safe_event(v)?;
                let started = std::time::Instant::now();
                let mut snapshot = match run.cancellation_snapshot(identity, profile) {
                    Ok(mut v) => {
                        v["identity"] = identity.clone();
                        v
                    }
                    Err(_) => {
                        json!({"event":"post_cancel_snapshot","observation":"unavailable","release_authority":false})
                    }
                };
                snapshot["verification_us"] = json!(lifecycle::elapsed_us(started));
                run.safe_event(snapshot)?;
                self.terminal_expected = true;
                Err(Error::State)
            }
            _ => Err(Error::State),
        }
    }
}
fn preflight(
    bytes: &[u8],
    receipt: &[u8],
    token: &str,
    now: u64,
    root: &Path,
    address: SocketAddr,
) -> Result<(Value, std::net::TcpListener), Error> {
    let m = authorize(bytes, receipt, token, now)?;
    disk(root)?;
    let listener = std::net::TcpListener::bind(address).map_err(|_| Error::State)?;
    listener.set_nonblocking(true).map_err(|_| Error::State)?;
    Ok((m, listener))
}
/// No execution is performed by plan. This entry point always requires separate exact consent.
pub fn execute(bytes: &[u8], receipt: &[u8], token: &str, root: &Path) -> Result<Value, Error> {
    let (m, listener) = preflight(
        bytes,
        receipt,
        token,
        lifecycle::epoch()?,
        root,
        "127.0.0.1:1237".parse().expect("constant"),
    )?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Error::State)?;
    let listener = {
        let _enter = runtime.enter();
        Arc::new(TcpListener::from_std(listener).map_err(|_| Error::State)?)
    };
    let backend = "127.0.0.1:1234".parse().expect("constant");
    let mut batch = Batch {
        runtime: &runtime,
        root,
        listener,
        backend,
        phase: 0,
        terminal_expected: false,
    };
    let result = lifecycle::owned_scope(
        &m,
        root,
        m["profiles"].as_array().ok_or(Error::State)?,
        TOTAL,
        &mut |run, identity, profile| batch.work(run, identity, profile),
    );
    let report = result?;
    if !batch.terminal_expected {
        return Err(Error::State);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use http_body_util::{BodyExt, Full};
    use hyper::{
        Response,
        body::{Body, Frame},
        service::service_fn,
    };
    use hyper_util::rt::TokioIo;
    use std::{
        pin::Pin,
        sync::atomic::{AtomicUsize, Ordering},
        task::{Context, Poll},
    };
    const UUID: &str = "12345678-1234-4234-8234-123456789abc";
    fn manifest() -> Value {
        let exe = std::env::current_exe().unwrap();
        plan(
            UUID,
            "synthetic/model",
            2000,
            &crate::r02_observer::configuration(
                exe.to_str().unwrap(),
                exe.to_str().unwrap(),
                &"a".repeat(64),
                "d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66",
            )
            .unwrap(),
        )
        .unwrap()
    }
    fn consent(m: &Value) -> Value {
        json!({"schema":"modelrelay-qualification-batch-consent-v2","reviewed_manifest":m,"approval_token":"reviewed-operator-token","operator_cleared_empty":true,"operator_exclusive_use_assumption":true,"accept_identifier_unload_toctou":true,"experimental_operator_idle_policy":true,"accept_left_resident_no_automatic_cleanup":true,"http_cancellation_correlation_unsupported":true})
    }
    #[test]
    fn exact_batch_consent_source_profiles_and_limits() {
        let m = manifest();
        let bytes = serde_json::to_vec(&m).unwrap();
        let r = serde_json::to_vec(&consent(&m)).unwrap();
        authorize(&bytes, &r, "reviewed-operator-token", 1).unwrap();
        assert!(authorize(&bytes, &r, "wrong-token-value", 1).is_err());
        assert!(authorize(&bytes, &r, "reviewed-operator-token", 1000).is_err());
        assert_eq!(m["limits"]["max_upstream_inferences"], 8);
        assert_eq!(m["limits"]["max_local_requests"], 9);
        for p in m["profiles"].as_array().unwrap() {
            assert_eq!(
                p["native_40_fields"]["fields"].as_array().unwrap().len(),
                40
            );
        }
        assert_ne!(
            m["profiles"][0]["temporary_identifier"],
            m["profiles"][2]["temporary_identifier"]
        );
        for pointer in [
            "/requests/initial_architect/max_tokens",
            "/limits/max_upstream_inferences",
            "/sources/batch",
            "/sources/report",
            "/recovery",
            "/profiles/0/native_40_fields",
            "/observer/sdk_sha256",
        ] {
            let mut changed = m.clone();
            *changed.pointer_mut(pointer).unwrap() = json!("changed");
            assert!(
                authorize(
                    &serde_json::to_vec(&changed).unwrap(),
                    &serde_json::to_vec(&consent(&changed)).unwrap(),
                    "reviewed-operator-token",
                    1
                )
                .is_err(),
                "{pointer}"
            );
        }
        let mut stale = m.clone();
        stale["schema"] = json!("modelrelay-qualification-batch-v1");
        assert!(
            authorize(
                &serde_json::to_vec(&stale).unwrap(),
                &serde_json::to_vec(&consent(&stale)).unwrap(),
                "reviewed-operator-token",
                1
            )
            .is_err()
        );
        let mut old_consent = consent(&m);
        old_consent["schema"] = json!("modelrelay-qualification-batch-consent-v1");
        assert!(
            authorize(
                &bytes,
                &serde_json::to_vec(&old_consent).unwrap(),
                "reviewed-operator-token",
                1
            )
            .is_err()
        );
        let mut denied = consent(&m);
        denied["accept_left_resident_no_automatic_cleanup"] = json!(false);
        assert!(
            authorize(
                &bytes,
                &serde_json::to_vec(&denied).unwrap(),
                "reviewed-operator-token",
                1
            )
            .is_err()
        );
    }
    #[test]
    fn batch_preflight_collision_and_source_drift_are_before_native_connection() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let m = manifest();
        let bytes = serde_json::to_vec(&m).unwrap();
        let receipt = serde_json::to_vec(&consent(&m)).unwrap();
        assert!(bytes.len() < crate::MAX_MESSAGE_BYTES);
        let event = start_event(&m);
        assert_eq!(event.as_object().unwrap().len(), 6);
        let event_text = serde_json::to_string(&event).unwrap();
        for forbidden in [
            "script_source_utf8",
            "sources",
            "messages",
            "tool_choice",
            "Reply with the single word fixture.",
        ] {
            assert!(!event_text.contains(forbidden));
        }

        disk(&root).unwrap();
        let collision = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        assert!(
            preflight(
                &bytes,
                &receipt,
                "reviewed-operator-token",
                1,
                &root,
                collision.local_addr().unwrap()
            )
            .is_err()
        );
        assert!(
            preflight(
                &bytes,
                &receipt,
                "wrong-token-value",
                1,
                &root,
                "127.0.0.1:0".parse().unwrap()
            )
            .is_err()
        );
        assert!(
            preflight(
                &bytes,
                &receipt,
                "reviewed-operator-token",
                1000,
                &root,
                "127.0.0.1:0".parse().unwrap()
            )
            .is_err()
        );
        let temp =
            std::env::temp_dir().join(format!("modelrelay-batch-source-{}", std::process::id()));
        std::fs::create_dir_all(temp.join("spikes/lmstudio-readonly/src")).unwrap();
        std::fs::write(
            temp.join("spikes/lmstudio-readonly/src/qualification_batch.rs"),
            b"drift",
        )
        .unwrap();
        assert!(
            preflight(
                &bytes,
                &receipt,
                "reviewed-operator-token",
                1,
                &temp,
                "127.0.0.1:0".parse().unwrap()
            )
            .is_err()
        );
        std::fs::remove_file(temp.join("spikes/lmstudio-readonly/src/qualification_batch.rs"))
            .unwrap();
        // Remove only this test's known empty directories; never recursive user cleanup.
        for suffix in [
            "spikes/lmstudio-readonly/src",
            "spikes/lmstudio-readonly",
            "spikes",
            "",
        ] {
            std::fs::remove_dir(temp.join(suffix)).unwrap();
        }
    }
    struct Stall(bool);
    impl Body for Stall {
        type Data = Bytes;
        type Error = std::convert::Infallible;
        fn poll_frame(
            mut self: Pin<&mut Self>,
            _: &mut Context<'_>,
        ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
            if self.0 {
                self.0 = false;
                Poll::Ready(Some(Ok(Frame::data(Bytes::from_static(
                    b"data: synthetic first frame\n\n",
                )))))
            } else {
                Poll::Pending
            }
        }
    }
    fn fixture(
        fault: u8,
        semantic_fault: usize,
    ) -> (usize, usize, usize, Vec<Value>, bool, Vec<Value>) {
        fixture_at(fault, semantic_fault, None)
    }
    fn fixture_at(
        fault: u8,
        semantic_fault: usize,
        export: Option<&Path>,
    ) -> (usize, usize, usize, Vec<Value>, bool, Vec<Value>) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let m = manifest();
        let ids: Vec<Value> = m["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["temporary_identifier"].clone())
            .collect();
        let observed = Arc::new(AtomicUsize::new(0));
        let counter = observed.clone();
        let (listener,backend,_server)=runtime.block_on(async{
            let listener=Arc::new(TcpListener::bind("127.0.0.1:0").await.unwrap());
            let upstream=TcpListener::bind("127.0.0.1:0").await.unwrap();let backend=upstream.local_addr().unwrap();
            let server=tokio::spawn(async move{
                for index in 0..8 {
                    let (socket,_)=upstream.accept().await.unwrap();
                    let expected=ids[if index==0 {0}else if index==7 {2}else{1}].clone();let counter=counter.clone();
                    let service=service_fn(move |request:hyper::Request<hyper::body::Incoming>|{
                        let expected=expected.clone();let counter=counter.clone();
                        async move {
                            let body=request.into_body().collect().await.unwrap().to_bytes();let v:Value=serde_json::from_slice(&body).unwrap();
                            assert_eq!(v["model"],expected);assert_eq!(v["reasoning_effort"],"high");
                            counter.fetch_add(1,Ordering::SeqCst);
                            if index==7 {
                                assert_eq!(v["stream"],true);assert_eq!(v["max_tokens"],512);
                                if semantic_fault == 4 {
                                    return Ok::<_,std::convert::Infallible>(Response::new(Full::new(Bytes::from_static(b"data: [DONE]\n\n")).boxed_unsync()));
                                }
                                return Ok::<_,std::convert::Infallible>(Response::new(Stall(true).boxed_unsync()));
                            }
                            let bytes=if index==2 {
                                assert_eq!(v["stream"],true);
                                if semantic_fault == 6 { "data: [DONE]\n\n".to_string() } else {
                                "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"synthetic\"},\"finish_reason\":null}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"completion_tokens\":8}}\n\ndata: [DONE]\n\n".to_string()
                                }
                            }else if index==3 {
                                assert_eq!(v["tool_choice"],"required");assert_eq!(v["max_tokens"],512);assert_eq!(v["tools"].as_array().unwrap().len(),1);
                                json!({"choices":[{"finish_reason":"tool_calls","message":{"role":"assistant","content":null,"tool_calls":[{"id":"fixed-id","type":"function","function":{"name":"fixture_echo","arguments":if semantic_fault==1 {"{\"value\":\"wrong\"}"}else{"{\"value\":\"fixture\"}"}}}]}}],"usage":{"completion_tokens":8}}).to_string()
                            }else {
                                assert_eq!(v["max_tokens"],256);
                                if index==4 {assert_eq!(v["messages"][2]["tool_call_id"],"fixed-id");assert_eq!(v["messages"][2]["content"],"fixture");}
                                json!({"choices":[{"finish_reason":"stop","message":{"role":"assistant","content":if (semantic_fault==2 && index==0)||(semantic_fault==3 && index==5)||(semantic_fault==5 && index==1) {"bad"}else{"fixture"}}}],"usage":{"completion_tokens":8}}).to_string()
                            };
                            Ok(Response::new(Full::new(Bytes::from(bytes)).boxed_unsync()))
                        }
                    });
                    let _=hyper::server::conn::http1::Builder::new().keep_alive(false).serve_connection(TokioIo::new(socket),service).await;
                }
            });(listener,backend,server)
        });
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut batch = Batch {
            runtime: &runtime,
            root: &root,
            listener,
            backend,
            phase: 0,
            terminal_expected: false,
        };
        let temporary = std::env::temp_dir().join(format!(
            "modelrelay-batch-diagnostics-{}-{}",
            std::process::id(),
            rand::random::<u64>()
        ));
        let directory = export.unwrap_or(&temporary);
        std::fs::create_dir(directory).unwrap();
        let (result, unloads, loads) = lifecycle::tests::mock_profiles(
            fault,
            &mut |run, id, p| batch.work(run, id, p),
            false,
            Some((&m, directory)),
        );
        let journal_path = directory.join("journal.jsonl");
        let result_path = directory.join("result.json");
        let journal_text = std::fs::read_to_string(&journal_path).unwrap();
        let measured: Value =
            serde_json::from_slice(&std::fs::read(&result_path).unwrap()).unwrap();
        assert!(write_result(directory, &measured).is_err());
        if export.is_none() {
            std::fs::remove_file(journal_path).unwrap();
            std::fs::remove_file(result_path).unwrap();
            std::fs::remove_dir(directory).unwrap();
        }
        let events: Vec<Value> = journal_text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert!(!journal_text.contains("fixed-id"));
        assert_eq!(measured, report(&m, &events));
        assert_eq!(result.is_ok(), batch.terminal_expected);
        (
            loads,
            unloads,
            observed.load(Ordering::SeqCst),
            measured["phases"].as_array().unwrap().clone(),
            batch.terminal_expected,
            events,
        )
    }
    // Opt-in, test-only evidence for independent reconstruction. A single fresh
    // directory name is accepted, never an arbitrary output path.
    #[test]
    fn export_mock_journals() {
        let Ok(name) = std::env::var("MODELRELAY_MOCK_BATCH_DIR") else {
            return;
        };
        assert!(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        );
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../local")
            .join(name);
        std::fs::create_dir(&root).unwrap();
        let create = |path| {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .unwrap()
        };
        let m = manifest();
        serde_json::to_writer(create(root.join("manifest.json")), &m).unwrap();
        for (label, native, http) in [
            ("complete", 0, 0),
            ("early", 0, 1),
            ("unavailable", 14, 0),
            ("eof", 0, 4),
        ] {
            fixture_at(native, http, Some(&root.join(label)));
        }
    }
    #[test]
    fn actual_native_http_full_batch_and_terminal_no_cleanup() {
        let (loads, unloads, upstream, summaries, terminal, _) = fixture(0, 0);
        assert_eq!((loads, unloads, upstream), (3, 2, 8));
        assert!(terminal);
        assert_eq!(summaries.len(), 4);
        assert_eq!(summaries[2]["queued_cancel_upstream"], 0);
        assert_eq!(summaries[2]["fifo_exchange_order"], json!([1, 2]));
        assert_eq!(summaries[3]["p04_fail_closed"], true);
        assert_eq!(summaries[3]["automatic_unload"], false);
    }
    #[test]
    fn actual_journal_result_and_terminal_variants() {
        let m = manifest();
        for (native, http, residency, active, efficiency, completed) in [
            (0, 0, "observed_same_identity_full40", "PASS", "PASS", 7),
            (14, 0, "unknown", "PASS", "PARTIAL", 7),
            (
                0,
                4,
                "observed_same_identity_full40",
                "NOT_EXERCISED",
                "PARTIAL",
                8,
            ),
        ] {
            let (loads, unloads, upstream, _, terminal, events) = fixture(native, http);
            assert!(terminal);
            let result = report(&m, &events);
            assert_eq!(result["local_requests"], 9);
            assert_eq!(result["upstream_inferences"], upstream);
            assert_eq!(result["response_complete"], completed);
            assert_eq!(result["response_interrupted"], 8 - completed);
            assert_eq!(result["queue_abandoned"], 1);
            assert_eq!(result["efficiency"]["loads"], loads);
            assert_eq!(result["efficiency"]["unloads"], unloads);
            assert_eq!(result["efficiency"]["unload_acknowledgements"], 2);
            assert_eq!(result["efficiency"]["sdk_observations"], 3);
            assert_eq!(result["efficiency"]["startup_loads"], 1);
            assert_eq!(result["efficiency"]["true_profile_transitions"], 2);
            assert_eq!(result["efficiency"]["same_profile_reloads"], 0);
            assert_eq!(result["efficiency"]["verdict"], efficiency);
            assert_eq!(result["active_http_fail_closed"], active);
            assert_eq!(result["final_residency"], residency);
            assert_eq!(result["candidate_idle_only"].is_null(), native == 14);
            assert_eq!(result["automatic_cleanup"], false);
            assert_eq!(result["backend_stop_requested"], false);
            assert!(result.get("final_model_left_resident").is_none());
        }
    }
    #[test]
    fn incomplete_or_contradictory_evidence_cannot_qualify() {
        let mut m = manifest();
        let (_, _, _, _, _, events) = fixture(0, 0);
        for i in 0..events.len() {
            let mut missing = events.clone();
            missing.remove(i);
            assert_eq!(
                report(&m, &missing)["efficiency"]["verdict"],
                "BLOCKED",
                "omitted {i}"
            );
        }
        for (event, key, wrong) in [
            ("upstream_attempt", "phase", json!("developer_fifo")),
            ("queue_abandoned", "admission_id", json!(2)),
            ("request_admitted", "duration_us", json!(1)),
            ("verified_config", "load_us", json!(-1)),
            ("unload_acknowledged", "identity", Value::Null),
            ("sdk_parity_verified", "observation", Value::Null),
            ("idle_verified", "verification_us", Value::Null),
            ("scenario_verdict", "verdict", json!("PARTIAL")),
            ("cancellation_summary", "gate_uncertain", json!(false)),
            ("cancellation_summary", "trigger_observed", json!(false)),
            ("post_cancel_snapshot", "release_authority", json!(true)),
        ] {
            let mut invalid = events.clone();
            invalid.iter_mut().find(|e| e["event"] == event).unwrap()[key] = wrong;
            assert_eq!(
                report(&m, &invalid)["efficiency"]["verdict"],
                "BLOCKED",
                "{event}.{key}"
            );
        }
        let mut reordered = events.clone();
        let i = reordered
            .iter()
            .position(|v| v["event"] == "unload_acknowledged")
            .unwrap();
        reordered.swap(i, i + 1);
        assert_eq!(report(&m, &reordered)["efficiency"]["verdict"], "BLOCKED");
        let mut repeated = events.clone();
        repeated
            .iter_mut()
            .filter(|e| e["event"] == "verified_config")
            .nth(1)
            .unwrap()["loadKV"] = m["profiles"][0]["native_40_fields"].clone();
        let result = report(&m, &repeated);
        assert_eq!(result["efficiency"]["same_profile_reloads"], 2);
        assert_eq!(result["efficiency"]["true_profile_transitions"], 0);
        assert_eq!(result["efficiency"]["verdict"], "BLOCKED");
        m["expected_metrics"]["loads"] = json!(4);
        assert_eq!(report(&m, &events)["efficiency"]["verdict"], "FAIL");
    }
    #[test]
    fn batch_semantic_stops_preserve_partial_counts() {
        for (fault, requests) in [(5, 2), (6, 3), (1, 4)] {
            let (loads, unloads, upstream, _, terminal, events) = fixture(0, fault);
            assert_eq!((loads, unloads, upstream), (2, 1, requests));
            assert!(!terminal);
            let result = report(&manifest(), &events);
            assert_eq!(result["local_requests"], requests);
            assert_eq!(result["upstream_inferences"], requests);
            assert_eq!(result["efficiency"]["true_profile_transitions"], 1);
            assert_eq!(result["efficiency"]["verdict"], "BLOCKED");
            assert_eq!(result["functional"], "BLOCKED");
            assert_eq!(result["final_residency"], "unknown");
        }
    }
    #[test]
    fn batch_native_busy_drift_identity_session_and_observer_fail_closed() {
        for fault in [1, 2, 3, 4, 5, 7, 8, 9, 10, 11, 12, 13] {
            let (loads, unloads, upstream, _, terminal, _) = fixture(fault, 0);
            assert!(loads <= 1);
            assert_eq!(unloads, 0);
            assert_eq!(upstream, 0);
            assert!(!terminal);
        }
    }
    #[test]
    fn batch_tool_quality_failure_never_followup_or_next_phase() {
        let (loads, unloads, upstream, _, terminal, _) = fixture(0, 1);
        assert_eq!((loads, unloads, upstream), (2, 1, 4));
        assert!(!terminal);
    }
    #[test]
    fn initial_and_fifo_semantic_failure_journal_fixed_reasons_before_stop() {
        for (fault, expected, phase) in [
            (2, (1, 0, 1), "initial_architect"),
            (3, (2, 1, 6), "developer_fifo"),
        ] {
            let (loads, unloads, upstream, _, terminal, events) = fixture(0, fault);
            assert_eq!((loads, unloads, upstream), expected);
            assert!(!terminal);
            let observation = events
                .iter()
                .find(|event| {
                    event["event"] == "batch_http_observation"
                        && event["phase"] == phase
                        && event["diagnostics"]["accepted"] == false
                })
                .unwrap();
            assert_eq!(observation["same_exchange_entity_equal"], true);
            assert_eq!(observation["diagnostics"]["content_exact_match"], false);
            assert!(
                observation["diagnostics"]["reasons"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("content_exact_match"))
            );
        }
    }
}

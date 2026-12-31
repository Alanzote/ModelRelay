//! One continuous connection, scoped to the adapter selected at build time.
#[cfg(test)]
use super::peer::Peer;
use super::wire::{Client, Identity, InstanceSpecifier, ResidentCheck, RpcCall, connect};
use crate::Profile;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::Path,
    time::{Duration, Instant},
};

#[cfg(test)]
mod acceptance;
pub(crate) mod bridge;

const MAX_DETAIL_LEN: usize = 200;
const MAX_KEY_LEN: usize = 64;
const MAX_KEYS_PER_GROUP: usize = 3;

pub(super) fn detail(msg: impl Into<String>) -> Option<String> {
    Some(truncate_ascii(&msg.into(), MAX_DETAIL_LEN))
}

fn truncate_ascii(raw: &str, max_len: usize) -> String {
    let mut out = String::new();
    let mut prev_space = false;
    for ch in raw.chars() {
        if matches!(ch, ' ' | '\t' | '\r' | '\n') {
            if !out.is_empty() && !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else if ch.is_ascii_graphic() {
            out.push(ch);
            prev_space = false;
        }
    }
    let trimmed = out.trim_end();
    if trimmed.len() <= max_len {
        return trimmed.to_owned();
    }
    let keep = max_len.saturating_sub(3);
    format!("{}...", trimmed[..keep].trim_end())
}

fn sanitize_key(key: &str) -> String {
    let mut clean = String::new();
    for ch in key.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-' | ':' | '/') {
            if clean.len() < MAX_KEY_LEN {
                clean.push(ch);
            }
        } else {
            return "<invalid-key>".to_owned();
        }
    }
    if clean.is_empty() {
        "<empty-key>".to_owned()
    } else if key.len() > MAX_KEY_LEN {
        format!("{}...", &clean[..MAX_KEY_LEN.saturating_sub(3)])
    } else {
        clean
    }
}

fn format_key_group(label: &str, keys: &[String]) -> Option<String> {
    if keys.is_empty() {
        return None;
    }
    let shown: Vec<&str> = keys
        .iter()
        .take(MAX_KEYS_PER_GROUP)
        .map(String::as_str)
        .collect();
    let extra = keys.len().saturating_sub(MAX_KEYS_PER_GROUP);
    if extra > 0 {
        Some(format!("{label} {} (+{extra} more)", shown.join(", ")))
    } else {
        Some(format!("{label} {}", shown.join(", ")))
    }
}

fn describe_config_drift(
    kind: &str,
    actual: &BTreeMap<String, Value>,
    expected: &BTreeMap<String, Value>,
) -> String {
    let extra: Vec<String> = actual
        .keys()
        .filter(|k| !expected.contains_key(*k))
        .map(|k| sanitize_key(k))
        .collect();
    let missing: Vec<String> = expected
        .keys()
        .filter(|k| !actual.contains_key(*k))
        .map(|k| sanitize_key(k))
        .collect();
    let changed: Vec<String> = actual
        .iter()
        .filter(|(k, v)| expected.get(*k).is_some_and(|exp| exp != *v))
        .map(|(k, _)| sanitize_key(k))
        .collect();
    let parts: Vec<String> = [
        format_key_group("extra", &extra),
        format_key_group("missing", &missing),
        format_key_group("changed", &changed),
    ]
    .into_iter()
    .flatten()
    .collect();
    let header = format!(
        "{kind} config drift ({} vs {} fields)",
        actual.len(),
        expected.len()
    );
    if parts.is_empty() {
        truncate_ascii(&header, MAX_DETAIL_LEN)
    } else {
        truncate_ascii(&format!("{header}: {}", parts.join("; ")), MAX_DETAIL_LEN)
    }
}

fn describe_identity_change(actual: &Identity, expected: &Identity, suffix: &str) -> String {
    let what = if actual.model_key != expected.model_key {
        "resident model changed"
    } else if actual.identifier != expected.identifier {
        "resident identifier changed"
    } else if actual.reference != expected.reference {
        "resident instance changed"
    } else if actual.device != expected.device {
        "resident device changed"
    } else {
        "resident identity changed"
    };
    truncate_ascii(&format!("{what}{suffix}"), MAX_DETAIL_LEN)
}

fn describe_processing_state(status: &Value, expected_call_id: u32) -> String {
    if status["type"] == "rpcResult"
        && status["callId"].as_u64() == Some(u64::from(expected_call_id))
    {
        let result = &status["result"];
        let state = result["status"].as_str().filter(|s| {
            !s.is_empty()
                && s.len() <= 32
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        });
        let queued = result["queued"].as_u64();
        return match (state, queued) {
            (Some(s), Some(q)) => format!("backend not idle (status={s}, queued={q})"),
            (Some(s), None) => format!("backend not idle (status={s})"),
            (None, Some(q)) => format!("backend not idle (queued={q})"),
            (None, None) => "unexpected processing state reply".to_owned(),
        };
    }
    "unexpected processing state reply".to_owned()
}

#[derive(Serialize)]
struct UnloadParam<'a> {
    identifier: &'a str,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct EmptyRpcResult {
    #[serde(rename = "type")]
    kind: String,
    call_id: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProcessingStateParam<'a> {
    specifier: InstanceSpecifier<'a>,
    throw_if_not_found: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ProcessingStateReply {
    #[serde(rename = "type")]
    kind: String,
    call_id: u32,
    result: ProcessingStateResult,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProcessingStateResult {
    status: String,
    queued: u64,
}

#[derive(Serialize)]
struct ConfigField<'a> {
    key: &'a str,
    value: &'a Value,
}

#[derive(Serialize)]
struct ConfigFields<'a> {
    fields: Vec<ConfigField<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LoadConfigLayer<'a> {
    layer_name: &'static str,
    config: ConfigFields<'a>,
}

#[derive(Serialize)]
struct LoadConfigStack<'a> {
    layers: [LoadConfigLayer<'a>; 1],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LoadModelParam<'a> {
    model_key: &'a str,
    identifier: &'a str,
    load_config_stack: LoadConfigStack<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ChannelCreate<'a, P: Serialize> {
    #[serde(rename = "type")]
    kind: &'static str,
    endpoint: &'a str,
    channel_id: u32,
    creation_parameter: P,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ChannelCloseReply {
    #[serde(rename = "type")]
    kind: String,
    channel_id: u32,
}

#[derive(Debug, PartialEq)]
enum Change {
    Loaded,
    Reused,
    Switched,
}

struct Receipt<'p> {
    identity: Identity,
    profile: &'p Profile,
}

enum State<'p> {
    Empty,
    Owned(Receipt<'p>),
    Blocked,
}

// This record can revoke permission, never grant ownership. Only complete
// cycles ending in verified empty may start a new session.
struct Journal(File);
impl Journal {
    fn open(path: &Path) -> Result<(Self, bool), ()> {
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .open(path)
            .map_err(|_| ())?;
        file.try_lock().map_err(|_| ())?;
        let mut bytes = Vec::new();
        (&mut file)
            .take(65537)
            .read_to_end(&mut bytes)
            .map_err(|_| ())?;
        let mut rest = bytes.strip_prefix(b"start\n").ok_or(())?;
        while let Some(tail) = rest.strip_prefix(b"load\nverified\nunload\nempty\n") {
            rest = tail
        }
        Ok((Self(file), rest.is_empty() && bytes.len() <= 65536))
    }
    fn record(&mut self, entry: &str) -> Result<(), ()> {
        writeln!(self.0, "{entry}")
            .and_then(|_| self.0.sync_all())
            .map_err(|_| ())
    }
}

struct Controller<'p> {
    client: Client,
    journal: Journal,
    state: State<'p>,
    // Initial observation on this connection. Never a receipt.
    observed: Option<Identity>,
}

impl<'p> Controller<'p> {
    #[cfg(test)]
    fn open(peer: &'p Peer, path: &Path) -> Result<Self, ()> {
        Self::connect_to(peer.address(), path)
    }
    fn connect_to(address: std::net::SocketAddr, path: &Path) -> Result<Self, ()> {
        let (journal, clean) = Journal::open(path)?;
        let mut client = connect(address)?;
        let observed = client.resident()?;
        if let Some(id) = &observed {
            // Read-only reconciliation cannot restore the previous connection's receipt.
            client.config("getLoadConfig", &id.reference)?;
            client.config("getBasePredictionConfig", &id.reference)?;
        }
        if client.resident()? != observed {
            return Err(());
        }
        let state = if clean && observed.is_none() {
            State::Empty
        } else {
            State::Blocked
        };
        Ok(Self {
            client,
            journal,
            state,
            observed,
        })
    }

    #[cfg(test)]
    fn select(&mut self, target: &'p Profile) -> Result<Change, Option<String>> {
        self.select_as(
            target,
            format!("fixture-{}", super::wire::random_hex()),
            &mut |_| {},
        )
    }

    fn select_as(
        &mut self,
        target: &'p Profile,
        identifier: String,
        on_progress: &mut dyn FnMut(u8),
    ) -> Result<Change, Option<String>> {
        // Any early return consumes the old authority, including uncertain I/O.
        let previous = std::mem::replace(&mut self.state, State::Blocked);
        let change = match previous {
            State::Blocked => return Err(detail("lifecycle controller already blocked")),
            State::Empty => Change::Loaded,
            State::Owned(receipt) => {
                if receipt.profile.model == target.model
                    && receipt.profile.load == target.load
                    && receipt.profile.prediction == target.prediction
                {
                    self.client.verify_idle(&receipt)?;
                    self.state = State::Owned(receipt);
                    return Ok(Change::Reused);
                }
                self.release(receipt)?;
                Change::Switched
            }
        };
        match self.client.resident_check() {
            Ok(ResidentCheck::Empty) => (),
            Ok(ResidentCheck::Single(_)) => {
                return Err(detail("unexpected resident present before load"));
            }
            Ok(ResidentCheck::Multiple(n)) => {
                return Err(detail(format!(
                    "multiple residents present before load ({n})"
                )));
            }
            Err(()) => return Err(detail("resident check before load failed")),
        }
        self.journal
            .record("load")
            .map_err(|()| detail("lifecycle journal write failed"))?;
        let identity = self
            .client
            .load(target, identifier, on_progress, &mut None)?;
        let receipt = Receipt {
            identity,
            profile: target,
        };
        self.client.verify_idle(&receipt)?;
        self.journal
            .record("verified")
            .map_err(|()| detail("lifecycle journal write failed"))?;
        self.state = State::Owned(receipt);
        Ok(change)
    }

    fn unload(&mut self) -> Result<(), Option<String>> {
        let State::Owned(receipt) = std::mem::replace(&mut self.state, State::Blocked) else {
            return Err(detail("no owned resident to unload"));
        };
        self.release(receipt)?;
        self.state = State::Empty;
        Ok(())
    }

    fn wait_idle(
        &mut self,
        timeout_ms: u64,
        min_idle_checks: u32,
        dwell_ms: u64,
    ) -> Result<(u64, u32), Option<String>> {
        let State::Owned(receipt) = std::mem::replace(&mut self.state, State::Blocked) else {
            return Err(detail("no owned resident for cancel settle"));
        };
        let result = self
            .client
            .wait_idle(&receipt, timeout_ms, min_idle_checks, dwell_ms)?;
        self.state = State::Owned(receipt);
        Ok(result)
    }

    fn release(&mut self, receipt: Receipt<'_>) -> Result<(), Option<String>> {
        let start = Instant::now();
        self.client.verify_idle(&receipt)?;
        self.journal
            .record("unload")
            .map_err(|()| detail("lifecycle journal write failed"))?;
        // Exclusive use is an external assumption. A snapshot cannot close the
        // identifier-only race against a real backend.
        if start.elapsed() > Duration::from_secs(1) {
            return Err(detail("pre-unload idle check exceeded 1s window"));
        }
        self.client.unload_verified(&receipt.identity, false)?;
        self.journal
            .record("empty")
            .map_err(|()| detail("lifecycle journal write failed"))
    }
}

fn valid_unload_reply(mut reply: Value, id: u32, allow_null: bool) -> bool {
    if allow_null
        && reply.get("result").is_some_and(Value::is_null)
        && let Some(obj) = reply.as_object_mut()
    {
        obj.remove("result");
    }
    serde_json::from_value::<EmptyRpcResult>(reply)
        .is_ok_and(|r| r.kind == "rpcResult" && r.call_id == id)
}

#[test]
fn calibration_accepts_only_correlated_void_or_null_unload_results() {
    use serde_json::json;
    let mut reply = json!({"type":"rpcResult","callId":4});
    assert!(valid_unload_reply(reply.clone(), 4, true));
    reply["result"] = Value::Null;
    assert!(valid_unload_reply(reply.clone(), 4, true));
    assert!(!valid_unload_reply(reply.clone(), 4, false));
    assert!(!valid_unload_reply(reply.clone(), 3, true));
    reply["result"] = json!(false);
    assert!(!valid_unload_reply(reply, 4, true));
}

impl Client {
    pub(super) fn unload_verified(
        &mut self,
        identity: &Identity,
        allow_null: bool,
    ) -> Result<(), Option<String>> {
        let id = self
            .sequence()
            .map_err(|()| detail("RPC sequence exhausted"))?;
        let reply = self
            .exchange(&RpcCall {
                kind: "rpcCall",
                call_id: id,
                endpoint: "unloadModel",
                parameter: Some(UnloadParam {
                    identifier: &identity.identifier,
                }),
            })
            .map_err(|()| detail("unload request failed"))?;
        if !valid_unload_reply(reply, id, allow_null) {
            return Err(detail("unexpected unload reply"));
        }
        match self.resident_check() {
            Ok(ResidentCheck::Empty) => (),
            Ok(ResidentCheck::Single(_)) => {
                return Err(detail("resident still loaded after unload"));
            }
            Ok(ResidentCheck::Multiple(n)) => {
                return Err(detail(format!(
                    "multiple residents loaded after unload ({n})"
                )));
            }
            Err(()) => return Err(detail("post-unload resident check failed")),
        }
        Ok(())
    }

    pub(super) fn verify_resident_match(
        &mut self,
        expected: &Identity,
        suffix: &str,
    ) -> Result<(), Option<String>> {
        match self.resident_check() {
            Ok(ResidentCheck::Single(ref actual)) if actual == expected => Ok(()),
            Ok(ResidentCheck::Empty) => Err(detail(format!("resident disappeared{suffix}"))),
            Ok(ResidentCheck::Multiple(n)) => {
                Err(detail(format!("multiple residents loaded ({n}){suffix}")))
            }
            Ok(ResidentCheck::Single(ref actual)) => {
                Err(detail(describe_identity_change(actual, expected, suffix)))
            }
            Err(()) => Err(detail(format!("resident inventory check failed{suffix}"))),
        }
    }

    fn verify_idle(&mut self, receipt: &Receipt<'_>) -> Result<(), Option<String>> {
        let expected = &receipt.identity;
        self.check_processing_idle(expected)?;
        self.verify_settings(receipt)
    }

    pub(super) fn check_processing_idle(
        &mut self,
        expected: &Identity,
    ) -> Result<(), Option<String>> {
        self.verify_resident_match(expected, "")?;
        let reference = &expected.reference;
        let id = self
            .sequence()
            .map_err(|()| detail("RPC sequence exhausted"))?;
        let status = self
            .exchange(&RpcCall {
                kind: "rpcCall",
                call_id: id,
                endpoint: "getInstanceProcessingState",
                parameter: Some(ProcessingStateParam {
                    specifier: InstanceSpecifier {
                        kind: "instanceReference",
                        instance_reference: reference,
                    },
                    throw_if_not_found: true,
                }),
            })
            .map_err(|()| detail("processing state query failed"))?;
        let idle = serde_json::from_value::<ProcessingStateReply>(status.clone()).is_ok_and(|r| {
            r.kind == "rpcResult"
                && r.call_id == id
                && r.result.status == "idle"
                && r.result.queued == 0
        });
        if !idle {
            return Err(detail(describe_processing_state(&status, id)));
        }
        Ok(())
    }

    fn verify_settings(&mut self, receipt: &Receipt<'_>) -> Result<(), Option<String>> {
        let expected = &receipt.identity;
        let reference = &expected.reference;
        let actual_load = self
            .config("getLoadConfig", reference)
            .map_err(|()| detail("load config query failed"))?;
        if actual_load != receipt.profile.load {
            return Err(detail(describe_config_drift(
                "load",
                &actual_load,
                &receipt.profile.load,
            )));
        }
        let actual_prediction = self
            .config("getBasePredictionConfig", reference)
            .map_err(|()| detail("prediction config query failed"))?;
        if actual_prediction != receipt.profile.prediction {
            return Err(detail(describe_config_drift(
                "prediction",
                &actual_prediction,
                &receipt.profile.prediction,
            )));
        }
        self.verify_resident_match(expected, " during idle check")
    }

    fn wait_idle(
        &mut self,
        receipt: &Receipt<'_>,
        timeout_ms: u64,
        min_idle_checks: u32,
        dwell_ms: u64,
    ) -> Result<(u64, u32), Option<String>> {
        let expected = &receipt.identity;
        let reference = &expected.reference;
        let timeout_ms = timeout_ms.clamp(100, 120_000);
        let min_idle_checks = min_idle_checks.clamp(1, 5);
        let dwell_ms = dwell_ms.clamp(0, 2_000);
        let started = Instant::now();
        let outer_deadline = *self.deadline();
        let deadline = outer_deadline.min(started + Duration::from_millis(timeout_ms));
        let mut polls = 0u32;
        let mut consecutive_idle = 0u32;
        let mut last_busy = String::from("backend not idle");

        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err(detail(format!(
                    "cancel settle timed out after {}ms ({last_busy})",
                    started.elapsed().as_millis()
                )));
            }
            *self.deadline() = deadline.min(now + super::wire::TIMEOUT);
            self.verify_resident_match(expected, " during cancel settle")?;
            let id = self
                .sequence()
                .map_err(|()| detail("RPC sequence exhausted"))?;
            let status = self
                .exchange(&RpcCall {
                    kind: "rpcCall",
                    call_id: id,
                    endpoint: "getInstanceProcessingState",
                    parameter: Some(ProcessingStateParam {
                        specifier: InstanceSpecifier {
                            kind: "instanceReference",
                            instance_reference: reference,
                        },
                        throw_if_not_found: true,
                    }),
                })
                .map_err(|()| detail("processing state query failed during cancel settle"))?;
            polls = polls.saturating_add(1);
            let parsed = serde_json::from_value::<ProcessingStateReply>(status.clone())
                .ok()
                .filter(|r| r.kind == "rpcResult" && r.call_id == id);
            let Some(reply) = parsed else {
                return Err(detail(
                    "unexpected processing state reply during cancel settle",
                ));
            };
            if reply.result.status == "idle" && reply.result.queued == 0 {
                consecutive_idle += 1;
                if consecutive_idle >= min_idle_checks {
                    break;
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(detail(format!(
                        "cancel settle timed out during confirmation dwell after {}ms",
                        started.elapsed().as_millis()
                    )));
                }
                if dwell_ms > 0 {
                    std::thread::sleep(Duration::from_millis(dwell_ms).min(remaining));
                }
            } else {
                consecutive_idle = 0;
                last_busy = describe_processing_state(&status, id);
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(detail(format!(
                        "cancel settle timed out after {}ms ({last_busy})",
                        started.elapsed().as_millis()
                    )));
                }
                std::thread::sleep(Duration::from_millis(100).min(remaining));
            }
        }

        // Verify full load/prediction config and final identity match after settling idle.
        *self.deadline() = outer_deadline.min(Instant::now() + super::wire::TIMEOUT);
        let actual_load = self
            .config("getLoadConfig", reference)
            .map_err(|()| detail("load config query failed after cancel settle"))?;
        if actual_load != receipt.profile.load {
            return Err(detail(describe_config_drift(
                "load",
                &actual_load,
                &receipt.profile.load,
            )));
        }
        let actual_prediction = self
            .config("getBasePredictionConfig", reference)
            .map_err(|()| detail("prediction config query failed after cancel settle"))?;
        if actual_prediction != receipt.profile.prediction {
            return Err(detail(describe_config_drift(
                "prediction",
                &actual_prediction,
                &receipt.profile.prediction,
            )));
        }
        self.verify_resident_match(expected, " after cancel settle")?;
        let settled_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        Ok((settled_ms, polls))
    }

    pub(super) fn load(
        &mut self,
        profile: &Profile,
        identifier: String,
        on_progress: &mut dyn FnMut(u8),
        success: &mut Option<Identity>,
    ) -> Result<Identity, Option<String>> {
        let channel = self
            .sequence()
            .map_err(|()| detail("RPC sequence exhausted"))?;

        let fields: Vec<_> = profile
            .load
            .iter()
            .map(|(key, value)| ConfigField { key, value })
            .collect();
        self.send(&ChannelCreate {
            kind: "channelCreate",
            endpoint: "loadModel",
            channel_id: channel,
            creation_parameter: LoadModelParam {
                model_key: &profile.model,
                identifier: &identifier,
                load_config_stack: LoadConfigStack {
                    layers: [LoadConfigLayer {
                        layer_name: "apiOverride",
                        config: ConfigFields { fields },
                    }],
                },
            },
        })
        .map_err(|()| detail("load request failed"))?;
        let mut resolved = false;

        let mut last_pct = None;
        for _ in 0..1024 {
            let reply = self
                .receive()
                .map_err(|()| detail("load stream interrupted"))?;
            if serde_json::from_value::<ChannelCloseReply>(reply.clone())
                .is_ok_and(|r| r.kind == "channelClose" && r.channel_id == channel)
            {
                return success.take().ok_or_else(|| {
                    detail(if !resolved {
                        "model load closed before resolving model (check LM Studio and relay.json)"
                    } else {
                        "load closed before completion"
                    })
                });
            }
            if reply["channelId"].as_u64() == Some(channel.into())
                && reply["type"] == "channelError"
            {
                return Err(detail(if !resolved {
                    "configured model not found or could not be loaded in LM Studio (check LM Studio and relay.json)"
                } else {
                    "model load failed in LM Studio"
                }));
            }
            if success.is_some()
                || reply["channelId"].as_u64() != Some(channel.into())
                || reply["type"] != "channelSend"
                || reply.as_object().is_none_or(|o| o.len() != 3)
            {
                return Err(detail("unexpected load channel frame"));
            }
            let message = &reply["message"];
            if message.as_object().is_none_or(|o| o.len() != 2) {
                return Err(detail("unexpected load message shape"));
            }
            match message["type"].as_str() {
                Some("resolved") if !resolved && message["info"]["modelKey"] == profile.model => {
                    resolved = true
                }
                Some("progress")
                    if message["progress"]
                        .as_f64()
                        .is_some_and(|n| (0.0..=1.0).contains(&n)) =>
                {
                    let pct = (message["progress"].as_f64().unwrap() * 100.0)
                        .round()
                        .clamp(0.0, 100.0) as u8;
                    if last_pct != Some(pct) {
                        last_pct = Some(pct);
                        on_progress(pct);
                    }
                }
                Some("success") if resolved => {
                    let info = Identity::parse(&message["info"])
                        .map_err(|()| detail("load succeeded with invalid identity"))?;
                    if info.model_key != profile.model
                        || info.identifier != identifier
                        || info.device != Some(Value::Null)
                    {
                        return Err(detail("load succeeded with unexpected identity"));
                    }
                    *success = Some(info);
                }
                Some("resolved") if !resolved => {
                    return Err(detail(
                        "configured model not found as expected in LM Studio (resolved model key mismatch; check LM Studio and relay.json)",
                    ));
                }
                Some("resolved") => return Err(detail("duplicate load resolve message")),
                Some("progress") => return Err(detail("load reported invalid progress value")),
                Some("success") => return Err(detail("load succeeded before resolve")),
                _ => return Err(detail("unexpected load message type")),
            }
        }
        Err(detail("load exceeded frame limit"))
    }
}

//! OFFLINE ONLY. Pure command drafts and mock-message reduction; no production socket caller.
//! Freshness, backend generation, exclusive use and proven idle are trusted external assertions,
//! not discovered by this reducer. Native identifier-only unload still has a TOCTOU limitation.
use crate::profile::fingerprint;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

const FRESH: Duration = Duration::from_secs(1);
const OPERATION: Duration = Duration::from_secs(10);
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub model_key: String,
    pub identifier: String,
    pub instance_reference: String,
}
impl Identity {
    fn parse(v: &Value) -> Result<Self, Failure> {
        fn text(v: &Value) -> Result<String, Failure> {
            v.as_str()
                .filter(|s| !s.is_empty() && s.len() <= 4096)
                .map(str::to_owned)
                .ok_or(Failure::Identity)
        }
        // Local-device subset only. SDK supports remote devices, not qualified here.
        if v["type"] != "llm" || v.get("deviceIdentifier") != Some(&Value::Null) {
            return Err(Failure::Identity);
        }
        Ok(Self {
            model_key: text(&v["modelKey"])?,
            identifier: text(&v["identifier"])?,
            instance_reference: text(&v["instanceReference"])?,
        })
    }
}
/// A supplied observation must be a fresh complete resident list from the exact backend generation.
/// Each config is the complete native load KV, not a public-profile projection.
pub struct Observation {
    pub generation: String,
    pub observed_at: Instant,
    pub residents: Vec<(Identity, Value)>,
    pub exclusive_use: bool,
    pub residency_known: bool,
}
/// Caller asserts an independently established idle proof, bound to the same observation.
/// No installed quiescence API has been established; ordinary callers cannot yet supply this.
pub enum Activity {
    Unknown,
    Active,
    ProvenIdle {
        generation: String,
        instance_reference: String,
        observed_at: Instant,
    },
}
#[derive(Clone)]
struct Intent {
    model: String,
    identifier: String,
    config: String,
}
#[derive(Clone)]
struct Receipt {
    generation: String,
    identity: Identity,
    config: String,
    verified_at: Instant,
}
enum State {
    Empty,
    Loading {
        id: u32,
        intent: Intent,
        resolved: bool,
        success: Option<Identity>,
    },
    VerifyLoad {
        intent: Intent,
        identity: Identity,
        completed_at: Instant,
    },
    Owned(Receipt),
    Unloading {
        id: u32,
    },
    VerifyEmpty {
        completed_at: Instant,
    },
    Blocked,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    State,
    Stale,
    Residency,
    Identity,
    Config,
    Idle,
    ExclusiveUse,
    Protocol,
    Correlation,
    Remote,
    Timeout,
    Disconnected,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    Empty,
    Loading,
    VerifyLoad,
    Owned,
    Unloading,
    VerifyEmpty,
    Blocked,
}
pub struct Experiment {
    generation: String,
    allowed_identifiers: Vec<String>,
    ids: crate::Sequence,
    deadline: Option<Instant>,
    state: State,
}
impl Experiment {
    pub fn new(generation: String, allowed_identifiers: Vec<String>) -> Self {
        let state = if generation.is_empty() {
            State::Blocked
        } else {
            State::Empty
        };
        Self {
            generation,
            allowed_identifiers,
            ids: crate::Sequence::default(),
            deadline: None,
            state,
        }
    }
    #[cfg(test)]
    pub(crate) fn with_sequence(ids: crate::Sequence) -> Self {
        let mut experiment = Self::new("mock-generation".into(), vec!["mock-owned".into()]);
        experiment.ids = ids;
        experiment
    }
    pub fn status(&self) -> Status {
        match self.state {
            State::Empty => Status::Empty,
            State::Loading { .. } => Status::Loading,
            State::VerifyLoad { .. } => Status::VerifyLoad,
            State::Owned(_) => Status::Owned,
            State::Unloading { .. } => Status::Unloading,
            State::VerifyEmpty { .. } => Status::VerifyEmpty,
            State::Blocked => Status::Blocked,
        }
    }
    fn checked<T>(&mut self, r: Result<T, Failure>) -> Result<T, Failure> {
        if r.is_err() {
            self.state = State::Blocked;
        }
        r
    }
    fn active(&self, now: Instant) -> Result<(), Failure> {
        if matches!(self.state, State::Blocked) {
            return Err(Failure::State);
        }
        if self.deadline.is_some_and(|d| now >= d) {
            return Err(Failure::Timeout);
        }
        Ok(())
    }
    fn observation(&self, o: &Observation, now: Instant) -> Result<(), Failure> {
        if o.generation != self.generation
            || now
                .checked_duration_since(o.observed_at)
                .is_none_or(|d| d > FRESH)
        {
            return Err(Failure::Stale);
        }
        if !o.exclusive_use {
            return Err(Failure::ExclusiveUse);
        }
        if !o.residency_known {
            return Err(Failure::Residency);
        }
        Ok(())
    }
    fn id(&mut self) -> Result<u32, Failure> {
        self.ids.take().ok_or(Failure::State)
    }
    /// Draft only. Requires sole empty backend and explicitly allowlisted temporary identifier.
    pub fn draft_load(
        &mut self,
        model: &str,
        identifier: &str,
        profile: &crate::profile::ValidatedProfile,
        o: &Observation,
        now: Instant,
    ) -> Result<Value, Failure> {
        let r = (|| {
            self.active(now)?;
            self.observation(o, now)?;
            if !matches!(self.state, State::Empty) {
                return Err(Failure::State);
            }
            if !o.residents.is_empty() {
                return Err(Failure::Residency);
            }
            if model.is_empty()
                || identifier.is_empty()
                || !self.allowed_identifiers.iter().any(|x| x == identifier)
            {
                return Err(Failure::Identity);
            }
            let native = profile.native();
            let config = fingerprint(native).map_err(|_| Failure::Config)?;
            let id = self.id()?;
            self.state = State::Loading {
                id,
                intent: Intent {
                    model: model.into(),
                    identifier: identifier.into(),
                    config,
                },
                resolved: false,
                success: None,
            };
            self.deadline = Some(now + OPERATION);
            Ok(
                json!({"type":"channelCreate","endpoint":"loadModel","channelId":id,"creationParameter":{"modelKey":model,"identifier":identifier,"loadConfigStack":{"layers":[{"layerName":"apiOverride","config":native}]}}}),
            )
        })();
        self.checked(r)
    }
    /// Load success alone is never ownership. Wait for clean channel close then verify all evidence.
    pub fn verify(&mut self, o: &Observation, now: Instant) -> Result<(), Failure> {
        let r = (|| {
            self.active(now)?;
            self.observation(o, now)?;
            match &self.state {
                State::VerifyLoad {
                    intent,
                    identity,
                    completed_at,
                } => {
                    if o.observed_at < *completed_at {
                        return Err(Failure::Stale);
                    }
                    if o.residents.len() != 1 || o.residents[0].0 != *identity {
                        return Err(Failure::Residency);
                    }
                    let actual = fingerprint(&o.residents[0].1).map_err(|_| Failure::Config)?;
                    if actual != intent.config {
                        return Err(Failure::Config);
                    }
                    self.state = State::Owned(Receipt {
                        generation: self.generation.clone(),
                        identity: identity.clone(),
                        config: actual,
                        verified_at: o.observed_at,
                    });
                }
                State::VerifyEmpty { completed_at } => {
                    if o.observed_at < *completed_at {
                        return Err(Failure::Stale);
                    }
                    if !o.residents.is_empty() {
                        return Err(Failure::Residency);
                    }
                    self.state = State::Empty;
                }
                _ => return Err(Failure::State),
            }
            self.deadline = None;
            Ok(())
        })();
        self.checked(r)
    }
    /// Identifier-only native RPC. Receipt is private and can only arise from this run's verified
    /// load. Exact reference/config/sole residency, fresh idle proof AND exclusive use are required.
    pub fn draft_unload(
        &mut self,
        o: &Observation,
        activity: &Activity,
        now: Instant,
    ) -> Result<Value, Failure> {
        let r = (|| {
            self.active(now)?;
            self.observation(o, now)?;
            let State::Owned(receipt) = &self.state else {
                return Err(Failure::State);
            };
            if o.observed_at < receipt.verified_at {
                return Err(Failure::Stale);
            }
            if receipt.generation != o.generation
                || o.residents.len() != 1
                || o.residents[0].0 != receipt.identity
            {
                return Err(Failure::Residency);
            }
            if fingerprint(&o.residents[0].1).map_err(|_| Failure::Config)? != receipt.config {
                return Err(Failure::Config);
            }
            match activity {
                Activity::ProvenIdle {
                    generation,
                    instance_reference,
                    observed_at,
                } if generation == &receipt.generation
                    && instance_reference == &receipt.identity.instance_reference
                    && *observed_at == o.observed_at => {}
                _ => return Err(Failure::Idle),
            }
            let identifier = receipt.identity.identifier.clone();
            let id = self.id()?;
            self.state = State::Unloading { id };
            self.deadline = Some(now + OPERATION);
            Ok(
                json!({"type":"rpcCall","endpoint":"unloadModel","callId":id,"parameter":{"identifier":identifier}}),
            )
        })();
        self.checked(r)
    }
    pub fn receive(&mut self, bytes: &[u8], now: Instant) -> Result<(), Failure> {
        let r = self.receive_inner(bytes, now);
        self.checked(r)
    }
    fn receive_inner(&mut self, bytes: &[u8], now: Instant) -> Result<(), Failure> {
        self.active(now)?;
        if bytes.len() > crate::MAX_MESSAGE_BYTES {
            return Err(Failure::Protocol);
        }
        let crate::UniqueValue(v) = serde_json::from_slice(bytes).map_err(|_| Failure::Protocol)?;
        let o = v.as_object().ok_or(Failure::Protocol)?;
        match &mut self.state {
            State::Loading {
                id,
                intent,
                resolved,
                success,
            } => {
                if v["channelId"].as_u64() != Some(u64::from(*id)) {
                    return Err(Failure::Correlation);
                }
                match v["type"].as_str() {
                    Some("channelError") if o.len() == 3 && o.contains_key("error") => {
                        Err(Failure::Remote)
                    }
                    Some("channelClose") if o.len() == 2 => {
                        let identity = success.take().ok_or(Failure::Protocol)?;
                        self.state = State::VerifyLoad {
                            intent: intent.clone(),
                            identity,
                            completed_at: now,
                        };
                        Ok(())
                    }
                    Some("channelSend") if o.len() == 3 => {
                        let m = &v["message"];
                        let fields = m.as_object().ok_or(Failure::Protocol)?;
                        if success.is_some() {
                            return Err(Failure::Protocol);
                        }
                        match m["type"].as_str() {
                            Some("resolved")
                                if fields.len() == 2
                                    && !fields.contains_key("ambiguous")
                                    && !*resolved
                                    && m["info"]["modelKey"] == intent.model =>
                            {
                                *resolved = true;
                                Ok(())
                            }
                            Some("progress")
                                if fields.len() == 2
                                    && m["progress"]
                                        .as_f64()
                                        .is_some_and(|n| (0.0..=1.0).contains(&n)) =>
                            {
                                Ok(())
                            }
                            Some("success") if fields.len() == 2 && *resolved => {
                                let identity = Identity::parse(&m["info"])?;
                                if identity.model_key != intent.model
                                    || identity.identifier != intent.identifier
                                {
                                    return Err(Failure::Identity);
                                }
                                *success = Some(identity);
                                Ok(())
                            }
                            _ => Err(Failure::Protocol),
                        }
                    }
                    _ => Err(Failure::Protocol),
                }
            }
            State::Unloading { id } => {
                if v["callId"].as_u64() != Some(u64::from(*id)) {
                    return Err(Failure::Correlation);
                }
                match v["type"].as_str() {
                    Some("rpcError") if o.len() == 3 && o.contains_key("error") => {
                        Err(Failure::Remote)
                    }
                    // z.void() serializes undefined by omitting result. Explicit null is not void.
                    Some("rpcResult") if o.len() == 2 => {
                        self.state = State::VerifyEmpty { completed_at: now };
                        Ok(())
                    }
                    _ => Err(Failure::Protocol),
                }
            }
            _ => Err(Failure::State),
        }
    }
    /// A cancel draft immediately blocks: native SDK abort rejects without a quiescence ack.
    pub fn draft_cancel(&mut self, now: Instant) -> Result<Value, Failure> {
        let r = (|| {
            self.active(now)?;
            let State::Loading { id, .. } = self.state else {
                return Err(Failure::State);
            };
            Ok(json!({"type":"channelSend","channelId":id,"message":{"type":"cancel"}}))
        })();
        self.state = State::Blocked;
        r
    }
    pub fn disconnected(&mut self) -> Failure {
        self.state = State::Blocked;
        Failure::Disconnected
    }
    pub fn tick(&mut self, now: Instant) -> Result<(), Failure> {
        let r = self.active(now);
        self.checked(r)
    }
}

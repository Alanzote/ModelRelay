//! Adapter-local read-only protocol reducer and bounded developer transport.
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

// One namespace sequence covers both RPC calls and channels. No endpoint knowledge here.
// Single-threaded reducer/session state only; clones share the counter and cannot reset it.
#[derive(Clone, Default)]
struct Sequence(std::rc::Rc<std::cell::Cell<u32>>);
impl Sequence {
    fn take(&self) -> Option<u32> {
        let id = self.0.get();
        self.0.set(id.checked_add(1)?);
        Some(id)
    }
}

pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
pub const SESSION_TIMEOUT: Duration = Duration::from_secs(10);

// serde_json::Value normally accepts duplicate members by replacing earlier values.
// Reject them recursively, including inside opaque config values, to avoid ambiguity.
struct UniqueValue(Value);
impl<'de> Deserialize<'de> for UniqueValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct UniqueVisitor;
        impl<'de> Visitor<'de> for UniqueVisitor {
            type Value = UniqueValue;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("JSON without duplicate members")
            }
            fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                serde_json::Number::from_f64(v)
                    .map(|n| UniqueValue(Value::Number(n)))
                    .ok_or_else(|| E::custom("nonfinite number"))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(UniqueValue(v.into()))
            }
            fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
                Ok(UniqueValue(Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut values = Vec::new();
                while let Some(UniqueValue(v)) = seq.next_element()? {
                    values.push(v);
                }
                Ok(UniqueValue(Value::Array(values)))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut values = serde_json::Map::new();
                while let Some((k, UniqueValue(v))) = map.next_entry::<String, UniqueValue>()? {
                    if values.insert(k, v).is_some() {
                        return Err(de::Error::custom("duplicate member"));
                    }
                }
                Ok(UniqueValue(Value::Object(values)))
            }
        }
        deserializer.deserialize_any(UniqueVisitor)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Expired,
    Closed,
    State,
    TooLarge,
    Malformed,
    Unexpected,
    Correlation,
    Remote,
    InvalidResult,
}
#[derive(Clone, Copy)]
enum Read {
    Residents,
    Load,
    Prediction,
}
enum State {
    Auth,
    Ready,
    Waiting(u32, Read),
    Failed,
}

/// One bounded session; any protocol error poisons it. The caller supplies complete WS text
/// messages, enforces transport deadlines and closes the socket on error. This is NOT transport.
pub struct Session {
    state: State,
    deadline: Instant,
    ids: Sequence,
    residents: BTreeSet<String>,
}
impl Session {
    pub fn new(now: Instant) -> Self {
        Self::with_timeout(now, SESSION_TIMEOUT)
    }
    pub(crate) fn with_timeout(now: Instant, timeout: Duration) -> Self {
        Self {
            state: State::Auth,
            deadline: now + timeout,
            ids: Sequence::default(),
            residents: BTreeSet::new(),
        }
    }
    fn active(&self, now: Instant) -> Result<(), Error> {
        if matches!(self.state, State::Failed) {
            return Err(Error::Closed);
        }
        if now >= self.deadline {
            return Err(Error::Expired);
        }
        Ok(())
    }
    fn poison<T>(&mut self, result: Result<T, Error>) -> Result<T, Error> {
        if result.is_err() {
            self.state = State::Failed;
        }
        result
    }
    pub fn list_loaded(&mut self, now: Instant) -> Result<Value, Error> {
        self.request(Read::Residents, None, now)
    }
    /// Only an exact reference observed on this session may be inspected. It is not ownership.
    pub fn load_config(&mut self, reference: &str, now: Instant) -> Result<Value, Error> {
        self.request(Read::Load, Some(reference), now)
    }
    pub fn prediction_config(&mut self, reference: &str, now: Instant) -> Result<Value, Error> {
        self.request(Read::Prediction, Some(reference), now)
    }
    fn request(
        &mut self,
        read: Read,
        reference: Option<&str>,
        now: Instant,
    ) -> Result<Value, Error> {
        let result = (|| {
            self.active(now)?;
            if !matches!(self.state, State::Ready) {
                return Err(Error::State);
            }
            if let Some(reference) = reference
                && !self.residents.contains(reference)
            {
                return Err(Error::State);
            }
            let id = self.ids.take().ok_or(Error::State)?;
            let endpoint = match read {
                Read::Residents => "listLoaded",
                Read::Load => "getLoadConfig",
                Read::Prediction => "getBasePredictionConfig",
            };
            let mut message = json!({"type":"rpcCall", "callId":id, "endpoint":endpoint});
            // JS JSON.stringify omits undefined parameter on listLoaded; null is not undefined.
            if let Some(reference) = reference {
                message["parameter"] = json!({"specifier":{"type":"instanceReference", "instanceReference":reference}});
            }
            self.state = State::Waiting(id, read);
            Ok(message)
        })();
        self.poison(result)
    }
    pub fn receive(&mut self, bytes: &[u8], now: Instant) -> Result<Option<Value>, Error> {
        let result = self.receive_inner(bytes, now);
        self.poison(result)
    }
    fn receive_inner(&mut self, bytes: &[u8], now: Instant) -> Result<Option<Value>, Error> {
        self.active(now)?;
        if bytes.len() > MAX_MESSAGE_BYTES {
            return Err(Error::TooLarge);
        }
        let UniqueValue(value) = serde_json::from_slice(bytes).map_err(|_| Error::Malformed)?;
        let obj = value.as_object().ok_or(Error::Malformed)?;
        if matches!(self.state, State::Auth) {
            if obj.len() == 1 && value["success"] == true {
                self.state = State::Ready;
                return Ok(None);
            }
            return Err(if value["success"] == false {
                Error::Remote
            } else {
                Error::Unexpected
            });
        }
        let State::Waiting(id, read) = self.state else {
            return Err(Error::State);
        };
        if value["callId"].as_u64() != Some(u64::from(id)) {
            return Err(Error::Correlation);
        }
        match value["type"].as_str() {
            Some("rpcError") => return Err(Error::Remote),
            Some("rpcResult") => (),
            _ => return Err(Error::Unexpected),
        }
        if obj.len() != 3 || !obj.contains_key("result") {
            return Err(Error::Unexpected);
        }
        let result = value["result"].clone();
        match read {
            Read::Residents => {
                let residents = result.as_array().ok_or(Error::InvalidResult)?;
                let mut refs = BTreeSet::new();
                for resident in residents {
                    // Intentionally only identity-envelope validation, not complete SDK schema parity.
                    if resident["type"] != "llm"
                        || !resident["identifier"].is_string()
                        || !resident["modelKey"].is_string()
                    {
                        return Err(Error::InvalidResult);
                    }
                    let reference = resident["instanceReference"]
                        .as_str()
                        .filter(|v| !v.is_empty() && v.len() <= 4096)
                        .ok_or(Error::InvalidResult)?;
                    if !refs.insert(reference.to_owned()) {
                        return Err(Error::InvalidResult);
                    }
                }
                self.residents = refs;
            }
            Read::Load | Read::Prediction => {
                let fields = result
                    .get("fields")
                    .and_then(Value::as_array)
                    .ok_or(Error::InvalidResult)?;
                if result.as_object().map(|o| o.len()) != Some(1) {
                    return Err(Error::InvalidResult);
                }
                let mut keys = BTreeSet::new();
                for field in fields {
                    let key = field["key"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .ok_or(Error::InvalidResult)?;
                    if field.as_object().map(|o| o.len()) != Some(2)
                        || field.get("value").is_none()
                        || !keys.insert(key)
                    {
                        return Err(Error::InvalidResult);
                    }
                }
                // Every KV value is retained verbatim; no defaults or equivalence are inferred.
            }
        }
        self.state = State::Ready;
        Ok(Some(result))
    }
}
/// Pure offline experiments only; unreachable from the production read-only transport.
pub mod offline_lifecycle;
pub mod profile;
pub mod transport;

pub mod r02_executor;
pub mod r02_observer;
pub mod review_manifest;

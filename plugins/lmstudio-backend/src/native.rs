//! One read-only observation. Matching snapshots do not establish ownership.
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket, protocol::WebSocketConfig};

#[cfg(test)]
mod lifecycle;
#[cfg(test)]
mod peer;

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

#[derive(Default)]
pub(crate) struct Observation {
    pub model: Option<String>,
    pub load: BTreeMap<String, Value>,
    pub prediction: BTreeMap<String, Value>,
}

#[derive(PartialEq)]
struct Identity {
    model_key: String,
    identifier: String,
    reference: String,
    device: Option<Value>,
}

fn connect(endpoint: SocketAddr) -> Result<Client, ()> {
    if endpoint.ip() != Ipv4Addr::LOCALHOST || endpoint.port() == 0 {
        return Err(());
    }
    let deadline = Instant::now() + TIMEOUT;
    let stream = DeadlineStream {
        tcp: TcpStream::connect_timeout(&endpoint, TIMEOUT).map_err(|_| ())?,
        deadline,
        handshake_remaining: Some(16 * 1024),
    };
    let config = WebSocketConfig::default()
        .read_buffer_size(8192)
        .write_buffer_size(0)
        .max_write_buffer_size(MAX_MESSAGE_BYTES + 1024)
        .max_frame_size(Some(MAX_MESSAGE_BYTES))
        .max_message_size(Some(MAX_MESSAGE_BYTES));
    // The single handshake API never follows redirects.
    let (mut ws, _) = tungstenite::client::client_with_config(
        format!("ws://{endpoint}/llm"),
        stream,
        Some(config),
    )
    .map_err(|_| ())?;
    ws.get_mut().handshake_remaining = None;
    let mut client = Client { ws, next_id: 0 };
    let auth = client.exchange(json!({
        "authVersion": 1,
        "clientIdentifier": format!("guest:{}", random_hex()),
        "clientPasskey": random_hex(),
    }))?;
    if auth != json!({"success": true}) {
        return Err(());
    }
    Ok(client)
}

pub(crate) fn inspect(endpoint: SocketAddr) -> Result<Observation, ()> {
    let mut client = connect(endpoint)?;
    let deadline = client.ws.get_ref().deadline;
    let before = client.resident()?;
    let observation = match &before {
        None => Observation::default(),
        Some(identity) => Observation {
            model: Some(identity.model_key.clone()),
            load: client.config("getLoadConfig", &identity.reference)?,
            prediction: client.config("getBasePredictionConfig", &identity.reference)?,
        },
    };
    if client.resident()? != before || Instant::now() >= deadline {
        return Err(());
    }
    Ok(observation)
}

fn random_hex() -> String {
    rand::random::<[u8; 24]>()
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect()
}

struct Client {
    ws: WebSocket<DeadlineStream>,
    next_id: u32,
}

impl Client {
    fn exchange(&mut self, request: Value) -> Result<Value, ()> {
        self.send(request)?;
        self.receive()
    }

    fn send(&mut self, request: Value) -> Result<(), ()> {
        let text = request.to_string();
        if text.len() > MAX_MESSAGE_BYTES {
            return Err(());
        }
        self.ws.send(Message::text(text)).map_err(|_| ())
    }

    fn receive(&mut self) -> Result<Value, ()> {
        let Message::Text(reply) = self.ws.read().map_err(|_| ())? else {
            return Err(());
        };
        // Check before Value can silently replace duplicate members.
        serde_json::from_str::<UniqueMembers>(&reply).map_err(|_| ())?;
        serde_json::from_str(&reply).map_err(|_| ())
    }

    fn sequence(&mut self) -> Result<u32, ()> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(())?;
        Ok(id)
    }

    fn rpc(&mut self, endpoint: &str, reference: Option<&str>) -> Result<Value, ()> {
        let id = self.sequence()?;
        let mut request = json!({"type":"rpcCall","callId":id,"endpoint":endpoint});
        // listLoaded omits parameter entirely.
        if let Some(reference) = reference {
            request["parameter"] = json!({"specifier":{
                "type":"instanceReference", "instanceReference":reference
            }});
        }
        let mut reply = self.exchange(request)?;
        if reply.as_object().ok_or(())?.len() != 3
            || reply["type"] != "rpcResult"
            || reply["callId"].as_u64() != Some(u64::from(id))
        {
            return Err(());
        }
        Ok(reply.get_mut("result").ok_or(())?.take())
    }

    fn resident(&mut self) -> Result<Option<Identity>, ()> {
        let result = self.rpc("listLoaded", None)?;
        match result.as_array().ok_or(())?.as_slice() {
            [] => Ok(None),
            [info] => Identity::parse(info).map(Some),
            _ => Err(()),
        }
    }

    fn config(&mut self, endpoint: &str, reference: &str) -> Result<BTreeMap<String, Value>, ()> {
        let mut result = self.rpc(endpoint, Some(reference))?;
        if result.as_object().ok_or(())?.len() != 1 {
            return Err(());
        }
        let mut config = BTreeMap::new();
        for field in result["fields"].as_array_mut().ok_or(())? {
            if field.as_object().ok_or(())?.len() != 2 {
                return Err(());
            }
            let key = nonempty(&field["key"])?.to_owned();
            let value = field.get_mut("value").ok_or(())?.take();
            if config.insert(key, value).is_some() {
                return Err(());
            }
        }
        Ok(config)
    }
}

impl Identity {
    fn parse(info: &Value) -> Result<Self, ()> {
        let reference = nonempty(&info["instanceReference"])?;
        if info["type"] != "llm" || reference.len() > 4096 {
            return Err(());
        }
        Ok(Self {
            model_key: nonempty(&info["modelKey"])?.to_owned(),
            identifier: nonempty(&info["identifier"])?.to_owned(),
            reference: reference.to_owned(),
            device: info.get("deviceIdentifier").cloned(),
        })
    }
}

fn nonempty(value: &Value) -> Result<&str, ()> {
    value.as_str().filter(|s| !s.trim().is_empty()).ok_or(())
}

struct DeadlineStream {
    tcp: TcpStream,
    deadline: Instant,
    handshake_remaining: Option<usize>,
}
impl DeadlineStream {
    fn remaining(&self) -> io::Result<std::time::Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| io::Error::from(io::ErrorKind::TimedOut))
    }
}
impl Read for DeadlineStream {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.tcp.set_read_timeout(Some(self.remaining()?))?;
        let limit = self
            .handshake_remaining
            .unwrap_or(bytes.len())
            .min(bytes.len());
        if limit == 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        let count = self.tcp.read(&mut bytes[..limit])?;
        if let Some(remaining) = &mut self.handshake_remaining {
            *remaining -= count;
        }
        Ok(count)
    }
}
impl Write for DeadlineStream {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.tcp.set_write_timeout(Some(self.remaining()?))?;
        self.tcp.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.remaining()?;
        self.tcp.flush()
    }
}

pub(crate) struct UniqueMembers;
impl<'de> Deserialize<'de> for UniqueMembers {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Check;
        impl<'de> Visitor<'de> for Check {
            type Value = UniqueMembers;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("unique JSON members")
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<UniqueMembers, E> {
                Ok(UniqueMembers)
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<UniqueMembers, E> {
                Ok(UniqueMembers)
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<UniqueMembers, E> {
                Ok(UniqueMembers)
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<UniqueMembers, E> {
                Ok(UniqueMembers)
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<UniqueMembers, E> {
                Ok(UniqueMembers)
            }
            fn visit_unit<E: de::Error>(self) -> Result<UniqueMembers, E> {
                Ok(UniqueMembers)
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<UniqueMembers, A::Error> {
                while seq.next_element::<UniqueMembers>()?.is_some() {}
                Ok(UniqueMembers)
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<UniqueMembers, A::Error> {
                let mut keys = BTreeSet::new();
                while let Some(key) = map.next_key::<String>()? {
                    if !keys.insert(key) {
                        return Err(de::Error::custom("duplicate JSON member"));
                    }
                    map.next_value::<UniqueMembers>()?;
                }
                Ok(UniqueMembers)
            }
        }
        deserializer.deserialize_any(Check)
    }
}

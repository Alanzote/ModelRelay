//! Bounded guest WebSocket transport shared by the reader and isolated peer tests.
use serde::{
    Deserialize, Serialize,
    de::{self, Deserializer, MapAccess, SeqAccess, Visitor},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket, protocol::WebSocketConfig};

pub(super) const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

#[derive(PartialEq)]
pub(super) struct Identity {
    pub(super) model_key: String,
    pub(super) identifier: String,
    pub(super) reference: String,
    pub(super) device: Option<Value>,
}

#[allow(dead_code)]
#[derive(PartialEq)]
pub(super) enum ResidentCheck {
    Empty,
    Single(Identity),
    Multiple(usize),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthRequest {
    auth_version: u32,
    client_identifier: String,
    client_passkey: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthReply {
    success: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RpcCall<'a, P: Serialize> {
    #[serde(rename = "type")]
    pub(super) kind: &'static str,
    pub(super) call_id: u32,
    pub(super) endpoint: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) parameter: Option<P>,
}

#[derive(Serialize)]
pub(super) struct SpecifierParam<'a> {
    pub(super) specifier: InstanceSpecifier<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct InstanceSpecifier<'a> {
    #[serde(rename = "type")]
    pub(super) kind: &'static str,
    pub(super) instance_reference: &'a str,
}

pub(super) fn connect(endpoint: SocketAddr) -> Result<Client, ()> {
    connect_namespace(endpoint, "llm")
}

pub(super) fn connect_namespace(endpoint: SocketAddr, namespace: &str) -> Result<Client, ()> {
    if endpoint.ip() != Ipv4Addr::LOCALHOST || endpoint.port() == 0 {
        return Err(());
    }
    connect_authorized(endpoint, namespace, false)
}

pub(super) fn connect_authorized(
    endpoint: SocketAddr,
    namespace: &str,
    remote: bool,
) -> Result<Client, ()> {
    if endpoint.port() == 0
        || endpoint.ip().is_unspecified()
        || (!remote && !endpoint.ip().is_loopback())
    {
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
        format!("ws://{endpoint}/{namespace}"),
        stream,
        Some(config),
    )
    .map_err(|_| ())?;
    ws.get_mut().handshake_remaining = None;
    let mut client = Client { ws, next_id: 0 };
    let auth: AuthReply = serde_json::from_value(client.exchange(&AuthRequest {
        auth_version: 1,
        client_identifier: format!("guest:{}", random_hex()),
        client_passkey: random_hex(),
    })?)
    .map_err(|_| ())?;
    if !auth.success {
        return Err(());
    }
    Ok(client)
}

pub(super) fn random_hex() -> String {
    rand::random::<[u8; 24]>()
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect()
}

pub(super) struct Client {
    ws: WebSocket<DeadlineStream>,
    next_id: u32,
}

impl Client {
    pub(super) fn deadline(&mut self) -> &mut Instant {
        &mut self.ws.get_mut().deadline
    }
    pub(super) fn exchange(&mut self, request: &impl Serialize) -> Result<Value, ()> {
        self.send(request)?;
        self.receive()
    }

    pub(super) fn send(&mut self, request: &impl Serialize) -> Result<(), ()> {
        let text = serde_json::to_string(request).map_err(|_| ())?;
        if text.len() > MAX_MESSAGE_BYTES {
            return Err(());
        }
        self.ws.send(Message::text(text)).map_err(|_| ())
    }

    pub(super) fn receive(&mut self) -> Result<Value, ()> {
        let Message::Text(reply) = self.ws.read().map_err(|_| ())? else {
            return Err(());
        };
        // Check before Value can silently replace duplicate members.
        serde_json::from_str::<UniqueMembers>(&reply).map_err(|_| ())?;
        serde_json::from_str(&reply).map_err(|_| ())
    }

    pub(super) fn sequence(&mut self) -> Result<u32, ()> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(())?;
        Ok(id)
    }

    pub(super) fn rpc(&mut self, endpoint: &str, reference: Option<&str>) -> Result<Value, ()> {
        let id = self.sequence()?;
        // listLoaded omits parameter entirely.
        let request = RpcCall {
            kind: "rpcCall",
            call_id: id,
            endpoint,
            parameter: reference.map(|instance_reference| SpecifierParam {
                specifier: InstanceSpecifier {
                    kind: "instanceReference",
                    instance_reference,
                },
            }),
        };
        let mut reply = self.exchange(&request)?;
        if reply.as_object().ok_or(())?.len() != 3
            || reply["type"] != "rpcResult"
            || reply["callId"].as_u64() != Some(u64::from(id))
        {
            return Err(());
        }
        Ok(reply.get_mut("result").ok_or(())?.take())
    }

    pub(super) fn resident_check(&mut self) -> Result<ResidentCheck, ()> {
        let result = self.rpc("listLoaded", None)?;
        let items = result.as_array().ok_or(())?;
        match items.as_slice() {
            [] => Ok(ResidentCheck::Empty),
            [info] => Identity::parse(info).map(ResidentCheck::Single),
            many => Ok(ResidentCheck::Multiple(many.len())),
        }
    }

    pub(super) fn resident(&mut self) -> Result<Option<Identity>, ()> {
        match self.resident_check()? {
            ResidentCheck::Empty => Ok(None),
            ResidentCheck::Single(info) => Ok(Some(info)),
            ResidentCheck::Multiple(_) => Err(()),
        }
    }

    pub(super) fn config(
        &mut self,
        endpoint: &str,
        reference: &str,
    ) -> Result<BTreeMap<String, Value>, ()> {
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
    pub(super) fn parse(info: &Value) -> Result<Self, ()> {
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

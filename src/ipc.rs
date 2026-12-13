use crate::{
    Error, Result,
    config::{Plugin, capabilities, pin_image},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{json, value::RawValue};
use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};

const LIMIT: usize = 65536;
#[derive(Serialize)]
struct Request<'a, T> {
    id: u64,
    method: &'a str,
    params: T,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Success {
    id: u64,
    result: Box<RawValue>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Failure {
    id: u64,
    error: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    plugin: String,
    version: u32,
    capabilities: Vec<String>,
}

fn exchange(input: &mut impl Write, output: &mut impl Read, body: &[u8]) -> Result<Vec<u8>> {
    input
        .write_all(&(body.len() as u32).to_be_bytes())
        .and_then(|()| input.write_all(body))
        .and_then(|()| input.flush())
        .map_err(|_| Error::Disconnected)?;
    let mut prefix = [0; 4];
    output
        .read_exact(&mut prefix)
        .map_err(|_| Error::Disconnected)?;
    let n = u32::from_be_bytes(prefix) as usize;
    if !(1..=LIMIT).contains(&n) {
        return Err(Error::Protocol);
    }
    let mut bytes = vec![0; n];
    output
        .read_exact(&mut bytes)
        .map_err(|_| Error::Disconnected)?;
    Ok(bytes)
}

pub(crate) struct Session {
    child: Child,
    requests: Sender<Vec<u8>>,
    replies: Receiver<Result<Vec<u8>>>,
    id: u64,
    timeout: Duration,
    expires: Option<std::time::Instant>,
}
impl Drop for Session {
    fn drop(&mut self) {
        // Only this owned child. Never wait for a plugin to cooperate on EOF.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Session {
    pub fn start(
        plugin: &Plugin,
        pin: &str,
        timeout: Duration,
        expires: Option<std::time::Instant>,
    ) -> Result<Self> {
        let image = pin_image(&plugin.path, pin)?;
        let mut command = Command::new(&plugin.path);
        command
            .current_dir(plugin.path.parent().ok_or(Error::Path)?)
            .env_clear();
        if let Some(root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", root);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| Error::Launch)?;
        drop(image);
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let (requests, rx) = mpsc::channel::<Vec<u8>>();
        let (tx, replies) = mpsc::channel();
        let mut session = Self {
            child,
            requests,
            replies,
            id: 0,
            timeout,
            expires,
        };
        // Only one outstanding transaction. Put writes as well as reads behind
        // the deadline so a plugin that stops consuming stdin cannot stall the host.
        std::thread::Builder::new()
            .spawn(move || {
                for body in rx {
                    let response = exchange(&mut input, &mut output, &body);
                    let failed = response.is_err();
                    if tx.send(response).is_err() || failed {
                        break;
                    }
                }
            })
            .map_err(|_| Error::Launch)?;
        let hello: Hello = session.call("hello", json!({"min":1,"max":1}))?;
        let manifest = &plugin.manifest;
        if hello.version != 1
            || hello.plugin != manifest.id
            || !capabilities(&hello.capabilities)
            || hello.capabilities.len() != manifest.capabilities.len()
            || !manifest
                .capabilities
                .iter()
                .all(|c| hello.capabilities.contains(c))
        {
            return Err(Error::Handshake);
        }
        Ok(session)
    }

    pub fn call<T: Serialize, R: DeserializeOwned>(
        &mut self,
        method: &str,
        params: T,
    ) -> Result<R> {
        self.id = self.id.checked_add(1).ok_or(Error::Protocol)?;
        let body = serde_json::to_vec(&Request {
            id: self.id,
            method,
            params,
        })
        .map_err(|_| Error::Protocol)?;
        if body.len() > LIMIT {
            return Err(Error::Protocol);
        }
        let limit = match method {
            "qualify_load" => Duration::from_secs(130),
            "qualify_unload" => Duration::from_secs(40),
            _ => self.timeout,
        };
        let limit = if let Some(end) = self.expires {
            limit.min(
                end.checked_duration_since(std::time::Instant::now())
                    .ok_or(Error::Timeout)?,
            )
        } else {
            limit
        };
        self.requests.send(body).map_err(|_| Error::Disconnected)?;
        let bytes = self.replies.recv_timeout(limit).map_err(|e| match e {
            mpsc::RecvTimeoutError::Timeout => Error::Timeout,
            _ => Error::Disconnected,
        })??;
        if let Ok(reply) = serde_json::from_slice::<Success>(&bytes) {
            if reply.id == self.id {
                return serde_json::from_str(reply.result.get()).map_err(|_| Error::Protocol);
            }
        } else if let Ok(reply) = serde_json::from_slice::<Failure>(&bytes)
            && reply.id == self.id
            && reply.error == "rejected"
        {
            return Err(Error::Rejected);
        }
        Err(Error::Protocol)
    }
}

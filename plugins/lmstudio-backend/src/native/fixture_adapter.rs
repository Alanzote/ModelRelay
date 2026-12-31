use super::peer::Peer;
use crate::Profile;
use modelrelay_plugin_sdk::{backend::EndpointParams, manifest::HelloReply};
use serde_json::Value;
use std::{
    fs::File,
    io::{self, Read},
    net::SocketAddr,
    time::Instant,
};

fn mode() -> io::Result<String> {
    let mut s = String::new();
    match File::open("fault.txt") {
        Ok(file) => {
            file.take(64).read_to_string(&mut s)?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e),
    }
    Ok(s.trim().to_owned())
}

pub(super) struct Adapter(Peer);
impl Adapter {
    pub(super) fn new() -> Self {
        Self(Peer::new())
    }
    pub(super) fn hello() -> HelloReply {
        HelloReply {
            plugin: "lmstudio-fixture".to_owned(),
            version: 1,
            capabilities: vec![
                "validate".to_owned(),
                "inspect".to_owned(),
                "simulation".to_owned(),
                "http_cancel".to_owned(),
            ],
        }
    }
    pub(super) fn calibrate(_: &str) -> Result<Value, Option<String>> {
        Err(None)
    }
    pub(super) fn raw_engine(
        &mut self,
        _method: &str,
        _raw: &str,
        _req_id: u64,
        _output: &mut impl std::io::Write,
    ) -> Option<Result<Value, Option<String>>> {
        None
    }
    pub(super) fn setup(
        &mut self,
        method: &str,
        profiles: &[Profile],
        raw_params: &str,
    ) -> Result<(SocketAddr, Value), Option<String>> {
        if method != "sim_listen" || profiles.is_empty() {
            return Err(None);
        }
        let params: EndpointParams = serde_json::from_str(raw_params).map_err(|_| None)?;
        self.0.listen(params.endpoint).map_err(|()| None)?;
        let reply = serde_json::to_value(params).map_err(|_| None)?;
        Ok((self.0.address(), reply))
    }
    pub(super) fn operation(
        &mut self,
        method: &str,
        _params: &Value,
    ) -> Result<(&'static str, Instant), ()> {
        let fault = mode().map_err(|_| ())?;
        if fault == "reset" {
            self.0.reset_backend()
        } else {
            self.0.fault(&fault)
        }
        let op = match method {
            "sim_load" => "load",
            "sim_unload" => "unload",
            "snapshot" => "snapshot",
            "wait_idle" => {
                let wait_ms = _params["timeout_ms"]
                    .as_u64()
                    .ok_or(())?
                    .clamp(100, 120_000);
                return Ok((
                    "wait_idle",
                    Instant::now()
                        + std::time::Duration::from_millis(wait_ms)
                        + super::wire::TIMEOUT,
                ));
            }
            _ => return Err(()),
        };
        Ok((op, Instant::now() + super::wire::TIMEOUT))
    }
}

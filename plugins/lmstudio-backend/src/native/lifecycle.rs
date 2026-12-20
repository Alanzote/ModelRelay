//! One continuous connection, scoped to the adapter selected at build time.
#[cfg(test)]
use super::peer::Peer;
use super::wire::{Client, Identity, connect};
use crate::Profile;
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::Path,
    time::{Duration, Instant},
};

#[cfg(test)]
mod acceptance;
#[cfg(not(test))]
pub(crate) mod bridge;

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
    fn select(&mut self, target: &'p Profile) -> Result<Change, ()> {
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
    ) -> Result<Change, ()> {
        // Any early return consumes the old authority, including uncertain I/O.
        let previous = std::mem::replace(&mut self.state, State::Blocked);
        let change = match previous {
            State::Blocked => return Err(()),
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
        if self.client.resident()?.is_some() {
            return Err(());
        }
        self.journal.record("load")?;
        let identity = self.client.load(target, identifier, on_progress)?;
        let receipt = Receipt {
            identity,
            profile: target,
        };
        self.client.verify_idle(&receipt)?;
        self.journal.record("verified")?;
        self.state = State::Owned(receipt);
        Ok(change)
    }

    fn unload(&mut self) -> Result<(), ()> {
        let State::Owned(receipt) = std::mem::replace(&mut self.state, State::Blocked) else {
            return Err(());
        };
        self.release(receipt)?;
        self.state = State::Empty;
        Ok(())
    }

    fn release(&mut self, receipt: Receipt<'_>) -> Result<(), ()> {
        let start = Instant::now();
        self.client.verify_idle(&receipt)?;
        self.journal.record("unload")?;
        // Exclusive use is an external assumption. A snapshot cannot close the
        // identifier-only race against a real backend.
        if start.elapsed() > Duration::from_secs(1) {
            return Err(());
        }
        let id = self.client.sequence()?;
        let reply = self.client.exchange(json!({
            "type":"rpcCall", "callId":id, "endpoint":"unloadModel",
            "parameter":{"identifier":receipt.identity.identifier}
        }))?;
        if reply != json!({"type":"rpcResult","callId":id}) || self.client.resident()?.is_some() {
            return Err(());
        }
        self.journal.record("empty")
    }
}

impl Client {
    fn verify_idle(&mut self, receipt: &Receipt<'_>) -> Result<(), ()> {
        let expected = &receipt.identity;
        if self.resident()?.as_ref() != Some(expected) {
            return Err(());
        }
        let reference = &expected.reference;
        let id = self.sequence()?;
        let status = self.exchange(json!({
            "type":"rpcCall", "callId":id, "endpoint":"getInstanceProcessingState",
            "parameter":{
                "specifier":{"type":"instanceReference","instanceReference":reference},
                "throwIfNotFound":true
            }
        }))?;
        if status != json!({"type":"rpcResult","callId":id,"result":{"status":"idle","queued":0}})
            || self.config("getLoadConfig", reference)? != receipt.profile.load
            || self.config("getBasePredictionConfig", reference)? != receipt.profile.prediction
            || self.resident()?.as_ref() != Some(expected)
        {
            return Err(());
        }
        Ok(())
    }

    fn load(
        &mut self,
        profile: &Profile,
        identifier: String,
        on_progress: &mut dyn FnMut(u8),
    ) -> Result<Identity, ()> {
        let channel = self.sequence()?;

        let fields: Vec<_> = profile
            .load
            .iter()
            .map(|(key, value)| json!({"key":key,"value":value}))
            .collect();
        self.send(json!({
            "type":"channelCreate","endpoint":"loadModel","channelId":channel,
            "creationParameter":{
                "modelKey":profile.model,"identifier":identifier,
                "loadConfigStack":{"layers":[{"layerName":"apiOverride","config":{"fields":fields}}]}
            }
        }))?;
        let mut resolved = false;
        let mut success = None;
        let mut last_pct = None;
        for _ in 0..1024 {
            let reply = self.receive()?;
            if reply == json!({"type":"channelClose","channelId":channel}) {
                return success.ok_or(());
            }
            if success.is_some()
                || reply["channelId"].as_u64() != Some(channel.into())
                || reply["type"] != "channelSend"
                || reply.as_object().ok_or(())?.len() != 3
            {
                return Err(());
            }
            let message = &reply["message"];
            if message.as_object().ok_or(())?.len() != 2 {
                return Err(());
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
                    let info = Identity::parse(&message["info"])?;
                    if info.model_key != profile.model
                        || info.identifier != identifier
                        || info.device != Some(Value::Null)
                    {
                        return Err(());
                    }
                    success = Some(info);
                }
                _ => return Err(()),
            }
        }
        Err(())
    }
}

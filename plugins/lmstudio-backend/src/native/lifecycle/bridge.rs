//! Map the same simulation calls used by the HTTP scheduler to the isolated controller.
use super::{Change, Controller, Peer, Profile, State};
use crate::framing;
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{self, Read, Write},
    net::SocketAddr,
    path::Path,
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

fn setup(peer: &Peer, profiles: &[Profile], params: &Value) -> Result<(), ()> {
    let endpoint: SocketAddr = params["endpoint"]
        .as_str()
        .ok_or(())?
        .parse()
        .map_err(|_| ())?;
    if params != &json!({"endpoint":endpoint}) || profiles.is_empty() {
        return Err(());
    }
    peer.listen(endpoint)
}

fn dispatch<'p>(
    controller: &mut Controller<'p>,
    profiles: &'p [Profile],
    current: &mut Value,
    method: &str,
    params: Value,
) -> Result<Value, ()> {
    *controller.client.deadline() = Instant::now() + super::super::wire::TIMEOUT;
    match method {
        "snapshot" if params == json!({}) => {
            match &controller.state {
                State::Empty if current.is_null() && controller.client.resident()?.is_none() => (),
                State::Owned(receipt) if current["instance"] == receipt.identity.identifier => {
                    controller.client.verify_idle(receipt)?;
                }
                _ => return Err(()),
            }
            Ok(json!({"epoch":1,"resident":current,"idle":true}))
        }
        "sim_load" if current.is_null() && matches!(controller.state, State::Empty) => {
            let resident = &params["resident"];
            let id = resident["instance"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or(())?;
            if params != json!({"epoch":1,"resident":resident})
                || resident.as_object().ok_or(())?.len() != 5
                || !resident["profile"].is_string()
            {
                return Err(());
            }
            let request = json!({
                "model":resident["model"], "context":resident["context"],
                "settings":resident["settings"]
            });
            let expected = Profile::parse(&request.to_string()).ok_or(())?;
            let target = profiles.iter().find(|p| **p == expected).ok_or(())?;
            if controller.select_as(target, id.to_owned())? != Change::Loaded {
                return Err(());
            }
            *current = resident.clone();
            Ok(json!({"applied":true}))
        }
        "sim_unload"
            if !current.is_null()
                && params == json!({"epoch":1,"instance":current["instance"]}) =>
        {
            controller.unload()?;
            *current = Value::Null;
            Ok(json!({"applied":true}))
        }
        _ => Err(()),
    }
}

pub(crate) fn serve() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut previous = 0;
    let mut profiles = Vec::new();
    let peer = Peer::new();
    loop {
        let req = framing::read(&mut input, previous)?;
        let params: Value = serde_json::from_str(req.params.get())?;
        let result = match req.method.as_str() {
            "hello" if previous == 0 && params == json!({"min":1,"max":1}) => Some(
                json!({"plugin":"native-fixture","version":1,"capabilities":["validate","inspect","simulation"]}),
            ),
            "validate" if previous > 0 && profiles.len() < 128 => Profile::parse(req.params.get())
                .map(|p| {
                    profiles.push(p);
                    json!({"valid":true})
                }),
            "inspect" if !profiles.is_empty() => None,
            "sim_listen" if setup(&peer, &profiles, &params).is_ok() => {
                framing::reply(&mut output, req.id, Some(params))?;
                previous = req.id;
                break;
            }
            _ => None,
        };
        let rejected = result.is_none();
        framing::reply(&mut output, req.id, result)?;
        if rejected {
            return Ok(());
        }
        previous = req.id;
    }
    let path = Path::new("native.history");
    let mut file = File::create_new(path)?;
    file.write_all(b"start\n")?;
    file.sync_all()?;
    drop(file);
    let mut controller = Controller::open(&peer, path).map_err(|_| io::ErrorKind::InvalidData)?;
    if controller.observed.is_some() {
        return Ok(());
    }
    let mut current = Value::Null;
    loop {
        let req = framing::read(&mut input, previous)?;
        previous = req.id;
        let fault = mode()?;
        if fault == "reset" {
            peer.reset_backend()
        } else {
            peer.fault(&fault)
        }
        let result = dispatch(
            &mut controller,
            &profiles,
            &mut current,
            &req.method,
            serde_json::from_str(req.params.get())?,
        );
        let terminal = result.is_err();
        framing::reply(&mut output, req.id, result.ok())?;
        if terminal {
            return Ok(());
        }
    }
}

//! Map the same simulation calls used by the HTTP scheduler to the isolated controller.
use super::super::adapter::Adapter;
use super::super::wire::ResidentCheck;
use super::{Change, Controller, Profile, State, detail};
use crate::framing;
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{self, Write},
    path::Path,
};

impl Profile {
    // Residents carry the original five fields. Only match a profile that
    // already passed validation, including the exact complete settings maps.
    pub(crate) fn validated_resident<'a>(
        profiles: &'a [Self],
        resident: &Value,
    ) -> Option<&'a Self> {
        let expected = Self::from_settings(
            resident["model"].as_str()?.to_owned(),
            resident["context"].as_u64()?.try_into().ok()?,
            serde_json::from_value(resident["settings"].clone()).ok()?,
        )?;
        profiles.iter().find(|p| **p == expected)
    }
}

fn dispatch<'p>(
    controller: &mut Controller<'p>,
    profiles: &'p [Profile],
    current: &mut Value,
    req_id: u64,
    output: &mut impl Write,
    method: &str,
    params: Value,
) -> Result<Value, Option<String>> {
    match method {
        "snapshot" if params == json!({}) => {
            match &controller.state {
                State::Empty if current.is_null() => match controller.client.resident_check() {
                    Ok(ResidentCheck::Empty) => (),
                    Ok(ResidentCheck::Single(_)) => {
                        return Err(detail("unexpected resident loaded when empty expected"));
                    }
                    Ok(ResidentCheck::Multiple(n)) => {
                        return Err(detail(format!(
                            "multiple residents loaded ({n}) when empty expected"
                        )));
                    }
                    Err(()) => return Err(detail("resident inventory check failed")),
                },
                State::Owned(receipt) if current["instance"] == receipt.identity.identifier => {
                    controller.client.verify_idle(receipt)?;
                }
                _ => return Err(detail("snapshot state mismatch")),
            }
            Ok(json!({"epoch":1,"resident":current,"idle":true}))
        }
        "load" if current.is_null() && matches!(controller.state, State::Empty) => {
            let resident = &params["resident"];
            let id = resident["instance"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or(None)?;
            if params != json!({"epoch":1,"resident":resident})
                || resident.as_object().is_none_or(|o| o.len() != 5)
                || !resident["profile"].is_string()
            {
                return Err(None);
            }
            let target = Profile::validated_resident(profiles, resident).ok_or(None)?;
            let mut progress_ok = true;
            let changed = controller.select_as(target, id.to_owned(), &mut |pct| {
                if progress_ok && framing::progress(output, req_id, pct).is_err() {
                    progress_ok = false;
                }
            })?;
            if !progress_ok || changed != Change::Loaded {
                return Err(detail("load progress stream failed"));
            }
            *current = resident.clone();
            Ok(json!({"applied":true}))
        }
        "unload"
            if !current.is_null()
                && params == json!({"epoch":1,"instance":current["instance"]}) =>
        {
            controller.unload()?;
            *current = Value::Null;
            Ok(json!({"applied":true}))
        }
        _ => Err(None),
    }
}

pub(crate) fn serve() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut previous = 0;
    let mut profiles = Vec::new();
    let mut adapter = Adapter::new();
    let address = loop {
        let req = framing::read(&mut input, previous)?;
        let params: Value = serde_json::from_str(req.params.get())?;
        let reply = match req.method.as_str() {
            "hello" if previous == 0 && params == json!({"min":1,"max":1}) => Ok(Adapter::hello()),
            "validate" if previous > 0 && profiles.len() < 128 => Profile::parse(req.params.get())
                .map(|p| {
                    profiles.push(p);
                    json!({"valid":true})
                })
                .ok_or(None),
            "inspect" if !profiles.is_empty() => Err(None),
            method if previous > 0 => match adapter.setup(method, &profiles, &params) {
                Ok((address, response)) => {
                    framing::reply(&mut output, req.id, Some(response))?;
                    previous = req.id;
                    break address;
                }
                Err(detail) => Err(detail),
            },
            _ => Err(None),
        };
        match reply {
            Ok(value) => {
                framing::reply(&mut output, req.id, Some(value))?;
                previous = req.id;
            }
            Err(detail) => {
                framing::reply_rejected(&mut output, req.id, detail.as_deref())?;
                return Ok(());
            }
        }
    };
    let path = Path::new("native.history");
    let mut file = File::create_new(path)?;
    file.write_all(b"start\n")?;
    file.sync_all()?;
    drop(file);
    let mut controller =
        Controller::connect_to(address, path).map_err(|_| io::ErrorKind::InvalidData)?;
    if controller.observed.is_some() {
        return Ok(());
    }
    let mut current = Value::Null;
    loop {
        let req = framing::read(&mut input, previous)?;
        previous = req.id;
        let params = serde_json::from_str(req.params.get())?;
        let result = adapter
            .operation(&req.method, &params)
            .map_err(|()| None)
            .and_then(|(method, deadline)| {
                *controller.client.deadline() = deadline;
                dispatch(
                    &mut controller,
                    &profiles,
                    &mut current,
                    req.id,
                    &mut output,
                    method,
                    params,
                )
            });
        match result {
            Ok(value) => framing::reply(&mut output, req.id, Some(value))?,
            Err(detail) => {
                framing::reply_rejected(&mut output, req.id, detail.as_deref())?;
                return Ok(());
            }
        }
    }
}

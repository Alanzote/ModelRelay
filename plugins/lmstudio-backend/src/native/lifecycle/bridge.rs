//! Map the same simulation calls used by the HTTP scheduler to the isolated controller.
pub(in crate::native) mod metadata;
use super::super::adapter::Adapter;
use super::super::wire::ResidentCheck;
use super::{Change, Controller, Profile, State, detail};
use crate::framing;
use modelrelay_plugin_sdk::{
    EmptyParams,
    backend::{
        AppliedReply, LoadParams, ResidentSpec, SnapshotReply, UnloadParams, ValidateReply,
        WaitIdleParams, WaitIdleReply,
    },
    manifest::HelloParams,
};
use serde_json::Value;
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
        resident: &ResidentSpec,
    ) -> Option<&'a Self> {
        let expected = Self::from_settings(
            resident.model.clone(),
            resident.context,
            serde_json::from_value(resident.settings.clone()).ok()?,
        )?;
        profiles.iter().find(|p| **p == expected)
    }
}

fn dispatch<'p>(
    controller: &mut Controller<'p>,
    profiles: &'p [Profile],
    current: &mut Option<ResidentSpec>,
    req_id: u64,
    output: &mut impl Write,
    method: &str,
    raw_params: &str,
) -> Result<Value, Option<String>> {
    match method {
        "snapshot" => {
            serde_json::from_str::<EmptyParams>(raw_params).map_err(|_| None)?;
            match (&controller.state, current.as_ref()) {
                (State::Empty, None) => match controller.client.resident_check() {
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
                (State::Owned(receipt), Some(res))
                    if res.instance == receipt.identity.identifier =>
                {
                    controller.client.verify_idle(receipt)?;
                }
                _ => return Err(detail("snapshot state mismatch")),
            }
            serde_json::to_value(SnapshotReply {
                epoch: 1,
                resident: current.clone(),
                idle: true,
            })
            .map_err(|_| None)
        }
        "load" if current.is_none() && matches!(controller.state, State::Empty) => {
            let params: LoadParams = serde_json::from_str(raw_params).map_err(|_| None)?;
            if params.epoch != 1 || params.resident.instance.is_empty() {
                return Err(None);
            }
            let target = Profile::validated_resident(profiles, &params.resident).ok_or(None)?;
            let mut progress_ok = true;
            let changed =
                controller.select_as(target, params.resident.instance.clone(), &mut |pct| {
                    if progress_ok && framing::progress(output, req_id, pct).is_err() {
                        progress_ok = false;
                    }
                })?;
            if !progress_ok || changed != Change::Loaded {
                return Err(detail("load progress stream failed"));
            }
            *current = Some(params.resident);
            serde_json::to_value(AppliedReply { applied: true }).map_err(|_| None)
        }
        "unload" => {
            let Some(active) = current.as_ref() else {
                return Err(None);
            };
            let params: UnloadParams = serde_json::from_str(raw_params).map_err(|_| None)?;
            if params.epoch != 1 || params.instance != active.instance {
                return Err(None);
            }
            controller.unload()?;
            *current = None;
            serde_json::to_value(AppliedReply { applied: true }).map_err(|_| None)
        }
        "wait_idle" => {
            let Some(active) = current.as_ref() else {
                return Err(detail("no active resident for cancel settle"));
            };
            let params: WaitIdleParams = serde_json::from_str(raw_params).map_err(|_| None)?;
            if params.epoch != 1 || params.instance != active.instance {
                return Err(detail("cancel settle epoch or instance mismatch"));
            }
            let (settled_ms, polls) =
                controller.wait_idle(params.timeout_ms, params.min_idle_checks, params.dwell_ms)?;
            serde_json::to_value(WaitIdleReply {
                epoch: 1,
                resident: current.clone(),
                idle: true,
                settled_ms,
                polls,
            })
            .map_err(|_| None)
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
        let raw = req.params.get();
        let reply: Result<Value, Option<String>> = match req.method.as_str() {
            "hello"
                if previous == 0
                    && matches!(
                        serde_json::from_str::<HelloParams>(raw),
                        Ok(HelloParams { min: 1, max: 1 })
                    ) =>
            {
                serde_json::to_value(Adapter::hello()).map_err(|_| None)
            }
            method @ ("settings_schema" | "discover_models" | "starter_presets")
                if previous > 0
                    && Adapter::hello()
                        .capabilities
                        .iter()
                        .any(|cap| cap == method) =>
            {
                metadata::query(method, raw)
            }
            method
                if previous > 0
                    && matches!(
                        method,
                        "raw_engine_discover" | "raw_engine_start" | "raw_engine_stop"
                    ) =>
            {
                match adapter.raw_engine(method, raw, req.id, &mut output) {
                    Some(res) => res,
                    None => Err(None),
                }
            }
            "calibrate_profile"
                if previous > 0
                    && profiles.is_empty()
                    && Adapter::hello()
                        .capabilities
                        .iter()
                        .any(|c| c == modelrelay_plugin_sdk::backend::CAP_PROFILE_CALIBRATION) =>
            {
                Adapter::calibrate(raw)
            }
            "validate" if previous > 0 && profiles.len() < 128 => Profile::parse(raw)
                .and_then(|p| {
                    profiles.push(p);
                    serde_json::to_value(ValidateReply { valid: true }).ok()
                })
                .ok_or(None),
            "inspect" if !profiles.is_empty() => Err(None),
            method if previous > 0 => match adapter.setup(method, &profiles, raw) {
                Ok((address, response)) => {
                    framing::reply_ok(&mut output, req.id, response)?;
                    previous = req.id;
                    break address;
                }
                Err(detail) => Err(detail),
            },
            _ => Err(None),
        };
        match reply {
            Ok(value) => {
                framing::reply_ok(&mut output, req.id, value)?;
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
    let mut current: Option<ResidentSpec> = None;
    loop {
        let req = framing::read(&mut input, previous)?;
        previous = req.id;
        let raw = req.params.get();
        let params: Value = serde_json::from_str(raw)?;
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
                    raw,
                )
            });
        match result {
            Ok(value) => framing::reply_ok(&mut output, req.id, value)?,
            Err(detail) => {
                framing::reply_rejected(&mut output, req.id, detail.as_deref())?;
                return Ok(());
            }
        }
    }
}

//! Compiled only into unit tests. Every endpoint comes from an owned ephemeral listener.
use super::*;
use crate::offline_lifecycle::{Activity, Experiment, Identity, Observation, Status};
use std::{net::TcpListener, thread, time::Duration};

fn profile() -> crate::profile::ValidatedProfile {
    crate::profile::ValidatedProfile::with_supplement(
        include_bytes!("../../../reference/lmstudio/qwen4-q6-64k.load.json"),
        crate::profile::LoadSupplement::EightCpuThreads,
    )
    .unwrap()
}
fn info() -> Value {
    json!({"type":"llm","identifier":"mock-owned","modelKey":"synthetic/mock","instanceReference":"mock-ref","deviceIdentifier":null})
}
fn packet(ws: &mut WebSocket<TcpStream>) -> Value {
    let Message::Text(text) = ws.read().unwrap() else {
        panic!("text required")
    };
    serde_json::from_str(&text).unwrap()
}
fn emit(ws: &mut WebSocket<TcpStream>, value: Value) {
    let _ = ws.send(Message::text(value.to_string()));
}
fn observation(client: &mut Client, experiment: &Experiment) -> Result<Observation, Error> {
    if matches!(
        experiment.status(),
        Status::Loading | Status::Unloading | Status::Blocked
    ) {
        return Err(Error::State);
    }
    let list = client.residents()?;
    let mut residents = Vec::new();
    for value in list.as_array().ok_or(Error::InvalidResult)? {
        if value.get("deviceIdentifier") != Some(&Value::Null) {
            return Err(Error::InvalidResult);
        }
        let identity = Identity {
            model_key: value["modelKey"]
                .as_str()
                .ok_or(Error::InvalidResult)?
                .into(),
            identifier: value["identifier"]
                .as_str()
                .ok_or(Error::InvalidResult)?
                .into(),
            instance_reference: value["instanceReference"]
                .as_str()
                .ok_or(Error::InvalidResult)?
                .into(),
        };
        let config = client.config(&identity.instance_reference, false)?;
        residents.push((identity, config));
    }
    // Synthetic test authority only: these are NOT backend capabilities or idle inference.
    Ok(Observation {
        generation: "mock-generation".into(),
        observed_at: Instant::now(),
        residents,
        exclusive_use: true,
        residency_known: true,
    })
}
fn lifecycle_read(client: &mut Client, experiment: &mut Experiment) -> Result<(), Error> {
    let result = (|| {
        if !matches!(experiment.status(), Status::Loading | Status::Unloading) {
            return Err(Error::State);
        }
        let Message::Text(text) = client.ws.read().map_err(|_| Error::Closed)? else {
            return Err(Error::Unexpected);
        };
        experiment
            .receive(text.as_bytes(), Instant::now())
            .map_err(|_| Error::Unexpected)
    })();
    if result.is_err() {
        experiment.disconnected();
    }
    result
}
fn cycle(client: &mut Client, experiment: &mut Experiment) -> Result<(), Error> {
    let empty = observation(client, experiment)?;
    let draft = experiment
        .draft_load(
            "synthetic/mock",
            "mock-owned",
            &profile(),
            &empty,
            Instant::now(),
        )
        .map_err(|_| Error::State)?;
    client.send(draft)?;
    while experiment.status() == Status::Loading {
        lifecycle_read(client, experiment)?;
    }
    assert_eq!(experiment.status(), Status::VerifyLoad); // Success alone has no receipt.
    let observed = observation(client, experiment)?;
    experiment
        .verify(&observed, Instant::now())
        .map_err(|_| Error::InvalidResult)?;
    let fresh = observation(client, experiment)?;
    let idle = Activity::ProvenIdle {
        generation: fresh.generation.clone(),
        instance_reference: "mock-ref".into(),
        observed_at: fresh.observed_at,
    };
    let draft = experiment
        .draft_unload(&fresh, &idle, Instant::now())
        .map_err(|_| Error::State)?;
    client.send(draft)?;
    lifecycle_read(client, experiment)?;
    let empty = observation(client, experiment)?;
    experiment
        .verify(&empty, Instant::now())
        .map_err(|_| Error::InvalidResult)
}
fn run<F>(timeout: Duration, server: F) -> Result<Status, Error>
where
    F: FnOnce(TcpStream) + Send + 'static,
{
    run_action(timeout, server, cycle)
}
// A single synchronous action owns the client throughout the entire cycle. No observation
// call can overlap a channel/unload action, and no independently scheduled operation exists.
fn run_action<F, A>(timeout: Duration, server: F, action: A) -> Result<Status, Error>
where
    F: FnOnce(TcpStream) + Send + 'static,
    A: FnOnce(&mut Client, &mut Experiment) -> Result<(), Error>,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let peer = thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        socket
            .set_write_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        server(socket);
    });
    let result = (|| {
        let mut client = Client::connect(addr, &format!("ws://{addr}/llm"), timeout)?;
        let mut experiment = Experiment::with_sequence(client.session.ids.clone());
        if action(&mut client, &mut experiment).is_err() {
            experiment.disconnected();
            assert_eq!(experiment.status(), Status::Blocked);
            return Err(Error::Closed);
        }
        Ok(experiment.status())
    })();
    peer.join().unwrap();
    result
}
fn authenticated(socket: TcpStream) -> WebSocket<TcpStream> {
    let mut ws = tungstenite::accept(socket).unwrap();
    let auth = packet(&mut ws);
    assert_eq!(auth["authVersion"], 1);
    assert!(
        auth["clientIdentifier"]
            .as_str()
            .unwrap()
            .starts_with("guest:")
    );
    assert_eq!(auth["clientPasskey"].as_str().unwrap().len(), 48);
    emit(&mut ws, json!({"success":true}));
    ws
}
fn start(ws: &mut WebSocket<TcpStream>) {
    assert_eq!(
        packet(ws),
        json!({"type":"rpcCall","endpoint":"listLoaded","callId":0})
    );
    emit(ws, json!({"type":"rpcResult","callId":0,"result":[]}));
    let load = packet(ws);
    assert_eq!(load["channelId"], 1);
    assert_eq!(load["endpoint"], "loadModel");
    assert_eq!(
        load["creationParameter"]["loadConfigStack"]["layers"][0]["config"],
        *profile().native()
    );
    assert_eq!(profile().native()["fields"].as_array().unwrap().len(), 40);
}
fn completed(ws: &mut WebSocket<TcpStream>) {
    for message in [
        json!({"type":"resolved","info":{"modelKey":"synthetic/mock"}}),
        json!({"type":"progress","progress":0.5}),
        json!({"type":"success","info":info()}),
    ] {
        emit(
            ws,
            json!({"type":"channelSend","channelId":1,"message":message}),
        );
    }
    emit(ws, json!({"type":"channelClose","channelId":1}));
}
#[test]
fn authenticated_cycle_uses_one_monotonic_namespace_and_full_verification() {
    assert_eq!(run(Duration::from_secs(2), |socket| {
        let mut ws = authenticated(socket);
        start(&mut ws); completed(&mut ws);
        for id in 2..6 {
            let request = packet(&mut ws);
            assert_eq!(request["callId"], id);
            let result = if id % 2 == 0 { assert_eq!(request["endpoint"],"listLoaded"); json!([info()]) }
                else { assert_eq!(request["endpoint"],"getLoadConfig"); profile().native().clone() };
            emit(&mut ws,json!({"type":"rpcResult","callId":id,"result":result}));
        }
        assert_eq!(packet(&mut ws),json!({"type":"rpcCall","endpoint":"unloadModel","callId":6,"parameter":{"identifier":"mock-owned"}}));
        emit(&mut ws,json!({"type":"rpcResult","callId":6}));
        assert_eq!(packet(&mut ws)["callId"],7);
        emit(&mut ws,json!({"type":"rpcResult","callId":7,"result":[]}));
    }).unwrap(), Status::Empty);
}
#[test]
fn lifecycle_wire_faults_and_replay_block_without_unload() {
    for fault in 0..13 {
        assert!(run(Duration::from_millis(200), move |socket| {
            let mut ws = authenticated(socket); start(&mut ws);
            match fault {
                0 => emit(&mut ws,json!({"type":"channelClose","channelId":1})),
                1 => emit(&mut ws,json!({"type":"channelError","channelId":1,"error":"suppressed"})),
                2 => emit(&mut ws,json!({"type":"channelSend","channelId":9,"message":{"type":"progress","progress":0.5}})),
                3 => { let _ = ws.send(Message::text("{")); },
                4 => { let _ = ws.send(Message::text("x".repeat(MAX_MESSAGE_BYTES+1))); },
                5 => thread::sleep(Duration::from_millis(250)),
                6 => { let m=json!({"type":"channelSend","channelId":1,"message":{"type":"resolved","info":{"modelKey":"synthetic/mock"}}}); emit(&mut ws,m.clone()); emit(&mut ws,m); },
                7 => emit(&mut ws,json!({"type":"channelSend","channelId":1,"message":{"type":"resolved","info":{"modelKey":"synthetic/mock"},"ambiguous":false}})),
                8 => { emit(&mut ws,json!({"type":"channelSend","channelId":1,"message":{"type":"resolved","info":{"modelKey":"synthetic/mock"}}})); emit(&mut ws,json!({"type":"channelSend","channelId":1,"message":{"type":"success","info":info()}})); },
                10 | 11 => {
                    for message in [json!({"type":"resolved","info":{"modelKey":"synthetic/mock"}}),json!({"type":"success","info":info()})] {
                        emit(&mut ws,json!({"type":"channelSend","channelId":1,"message":message}));
                    }
                    if fault == 10 { emit(&mut ws,json!({"type":"channelError","channelId":1,"error":"suppressed"})); }
                    else { emit(&mut ws,json!({"type":"channelSend","channelId":1,"message":{"type":"success","info":info()}})); }
                },
                12 => {
                    use tungstenite::protocol::frame::{Frame, coding::{Data, OpCode}};
                    for i in 0..3 {
                        if ws.send(Message::Frame(Frame::message(vec![b'x'; MAX_MESSAGE_BYTES/2], OpCode::Data(if i==0 {Data::Text} else {Data::Continue}), i==2))).is_err() { break; }
                    }
                },
                _ => (),
            }
        }).is_err());
    }
}

#[test]
fn extra_resident_and_additional_config_never_mint_receipt() {
    for extra_resident in [false, true] {
        assert!(
            run(Duration::from_secs(2), move |socket| {
                let mut ws = authenticated(socket);
                start(&mut ws);
                completed(&mut ws);
                assert_eq!(packet(&mut ws)["callId"], 2);
                let mut list = vec![info()];
                if extra_resident {
                    let mut other = info();
                    other["instanceReference"] = json!("external-ref");
                    list.push(other);
                }
                emit(
                    &mut ws,
                    json!({"type":"rpcResult","callId":2,"result":list}),
                );
                for id in 3..if extra_resident { 5 } else { 4 } {
                    assert_eq!(packet(&mut ws)["callId"], id);
                    let mut native = profile().native().clone();
                    if !extra_resident {
                        native["fields"]
                            .as_array_mut()
                            .unwrap()
                            .push(json!({"key":"unqualified.hardware","value":true}));
                    }
                    emit(
                        &mut ws,
                        json!({"type":"rpcResult","callId":id,"result":native}),
                    );
                }
                assert!(ws.read().is_err()); // Client closes without unload or replay.
            })
            .is_err()
        );
    }
}
#[test]
fn cancel_without_ack_keeps_gate_blocked() {
    assert!(
        run_action(
            Duration::from_secs(1),
            |socket| {
                let mut ws = authenticated(socket);
                start(&mut ws);
                assert_eq!(
                    packet(&mut ws),
                    json!({"type":"channelSend","channelId":1,"message":{"type":"cancel"}})
                );
                assert!(ws.read().is_err());
            },
            |client, experiment| {
                let empty = observation(client, experiment)?;
                let draft = experiment
                    .draft_load(
                        "synthetic/mock",
                        "mock-owned",
                        &profile(),
                        &empty,
                        Instant::now(),
                    )
                    .unwrap();
                client.send(draft)?;
                client.send(experiment.draft_cancel(Instant::now()).unwrap())?;
                assert_eq!(experiment.status(), Status::Blocked);
                assert!(
                    experiment
                        .draft_load(
                            "synthetic/mock",
                            "mock-owned",
                            &profile(),
                            &empty,
                            Instant::now()
                        )
                        .is_err()
                );
                Err(Error::Closed)
            }
        )
        .is_err()
    );
}
#[test]
fn lifecycle_progress_does_not_extend_absolute_io_deadline() {
    let start_time = Instant::now();
    assert!(run(Duration::from_millis(120), |socket| {
        let mut ws=authenticated(socket); start(&mut ws);
        for _ in 0..20 {
            thread::sleep(Duration::from_millis(20));
            if ws.send(Message::text(json!({"type":"channelSend","channelId":1,"message":{"type":"progress","progress":0.5}}).to_string())).is_err() {break;}
        }
    }).is_err());
    assert!(start_time.elapsed() < Duration::from_millis(600));
}

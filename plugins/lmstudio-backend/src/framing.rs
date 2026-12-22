use serde::Deserialize;
use serde_json::{Value, json, value::RawValue};
use std::io::{self, Read, Write};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    pub id: u64,
    pub method: String,
    pub params: Box<RawValue>,
}

pub fn read(input: &mut impl Read, previous: u64) -> io::Result<Request> {
    let mut header = [0u8; 4];
    input.read_exact(&mut header)?;
    let n = u32::from_be_bytes(header) as usize;
    if !(1..=65536).contains(&n) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; n];
    input.read_exact(&mut bytes)?;
    serde_json::from_slice::<crate::native::wire::UniqueMembers>(&bytes)?;
    let Request { id, method, params } = serde_json::from_slice(&bytes)?;
    if id <= previous {
        return Err(io::ErrorKind::InvalidData.into());
    }

    Ok(Request { id, method, params })
}
#[allow(dead_code)]
pub fn progress(output: &mut impl Write, id: u64, pct: u8) -> io::Result<()> {
    let body = serde_json::to_vec(&json!({"id":id,"progress":pct.min(100)}))?;
    output.write_all(&(body.len() as u32).to_be_bytes())?;
    output.write_all(&body)?;
    output.flush()
}

pub fn reply(output: &mut impl Write, id: u64, result: Option<Value>) -> io::Result<()> {
    match result {
        Some(value) => write_reply(output, &json!({"id":id,"result":value})),
        None => reply_rejected(output, id, None),
    }
}

#[allow(dead_code)]
pub fn reply_rejected(output: &mut impl Write, id: u64, detail: Option<&str>) -> io::Result<()> {
    let reply = match detail.filter(|s| !s.is_empty()) {
        Some(detail) => json!({"id":id,"error":"rejected","detail":detail}),
        None => json!({"id":id,"error":"rejected"}),
    };
    write_reply(output, &reply)
}

fn write_reply(output: &mut impl Write, reply: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(reply)?;
    if body.len() > 65536 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    output.write_all(&(body.len() as u32).to_be_bytes())?;
    output.write_all(&body)?;
    output.flush()?;

    Ok(())
}

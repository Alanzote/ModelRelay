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
    let reply = match result {
        Some(value) => json!({"id":id,"result":value}),
        None => json!({"id":id,"error":"rejected"}),
    };
    let body = serde_json::to_vec(&reply)?;
    if body.len() > 65536 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    output.write_all(&(body.len() as u32).to_be_bytes())?;
    output.write_all(&body)?;
    output.flush()?;

    Ok(())
}

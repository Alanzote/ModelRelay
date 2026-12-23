//! Bounded request reader for the two synthetic HTTP peers only.
use serde_json::Value;
use std::{
    io::Read,
    net::TcpStream,
    time::{Duration, Instant},
};
pub(crate) fn request(socket: &mut TcpStream) -> Option<Value> {
    const HEADER: usize = 16 * 1024;
    // Allow the full 8 MiB ingress fixture plus rewritten model and output fields.
    const BODY: usize = 8 * 1024 * 1024 + 4096;
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut bytes = Vec::new();
    let mut chunk = [0; 8192];
    let mut target = None;
    loop {
        socket
            .set_read_timeout(Some(deadline.checked_duration_since(Instant::now())?))
            .ok()?;
        let count = socket.read(&mut chunk).ok()?;
        if count == 0 {
            return None;
        }
        let start = bytes.len().saturating_sub(3);
        bytes.extend_from_slice(&chunk[..count]);
        if target.is_none() {
            let Some(pos) = bytes[start..].windows(4).position(|w| w == b"\r\n\r\n") else {
                if bytes.len() >= HEADER {
                    return None;
                }
                continue;
            };
            let end = start + pos;
            if end + 4 > HEADER {
                return None;
            }
            let mut lines = std::str::from_utf8(&bytes[..end]).ok()?.split("\r\n");
            if lines.next()? != "POST /v1/chat/completions HTTP/1.1" {
                return None;
            }
            let mut length = None;
            for line in lines {
                let (name, value) = line.split_once(':')?;
                if name.trim() != name || name.eq_ignore_ascii_case("transfer-encoding") {
                    return None;
                }
                if name.eq_ignore_ascii_case("content-length") {
                    let value = value.trim();
                    if length.is_some() || !value.bytes().all(|b| b.is_ascii_digit()) {
                        return None;
                    }
                    length = Some(value.parse::<usize>().ok().filter(|n| *n <= BODY)?);
                }
            }
            target = Some((end + 4, length?));
        }
        let (offset, length) = target?;
        if bytes.len() >= offset + length {
            return (bytes.len() == offset + length)
                .then(|| serde_json::from_slice(&bytes[offset..]).ok())
                .flatten();
        }
    }
}

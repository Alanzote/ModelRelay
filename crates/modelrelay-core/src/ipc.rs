use crate::{
    Error, Result,
    config::{Plugin, capabilities, pin_image},
};
use modelrelay_plugin_sdk::manifest::{HelloParams, HelloReply as Hello};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::value::RawValue;
use std::{
    io::{Read, Write},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    time::Duration,
};

const LIMIT: usize = 65536;
pub(crate) const MAX_DETAIL_LEN: usize = 240;

pub(crate) fn sanitize_detail(raw: &str) -> Option<String> {
    let mut out = String::new();
    let mut prev_space = false;
    for ch in raw.chars() {
        if matches!(ch, ' ' | '\t' | '\r' | '\n') {
            if !out.is_empty() && !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else if ch.is_ascii_graphic() {
            out.push(ch);
            prev_space = false;
        }
    }
    let trimmed = out.trim_end();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() <= MAX_DETAIL_LEN {
        Some(trimmed.to_owned())
    } else {
        let keep = MAX_DETAIL_LEN.saturating_sub(3);
        Some(format!("{}...", trimmed[..keep].trim_end()))
    }
}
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
    #[serde(default)]
    detail: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Progress {
    id: u64,
    progress: u8,
}

fn write_frame(input: &mut impl Write, body: &[u8]) -> Result<()> {
    input
        .write_all(&(body.len() as u32).to_be_bytes())
        .and_then(|()| input.write_all(body))
        .and_then(|()| input.flush())
        .map_err(|_| Error::Disconnected)
}

fn read_frame(output: &mut impl Read) -> Result<Vec<u8>> {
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
    pub closing: Arc<AtomicBool>,
    requests: Sender<Vec<u8>>,
    replies: Receiver<Result<Vec<u8>>>,
    id: u64,
    timeout: Duration,
    expires: Option<std::time::Instant>,
    last_detail: Option<String>,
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
        // Console Ctrl+C belongs to the host. Keep the plugin available for idle verification.
        use std::os::windows::process::CommandExt;
        let mut child = command
            .creation_flags(
                windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP
                    | windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
            )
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
            closing: Arc::default(),
            requests,
            replies,
            id: 0,
            timeout,
            expires,
            last_detail: None,
        };
        // Only one outstanding transaction. Put writes as well as reads behind
        // the deadline so a plugin that stops consuming stdin cannot stall the host.
        std::thread::Builder::new()
            .spawn(move || {
                'requests: for body in rx {
                    if let Err(error) = write_frame(&mut input, &body) {
                        let _ = tx.send(Err(error));
                        break;
                    }
                    let mut updates = 0u16;
                    loop {
                        let response = read_frame(&mut output);
                        let is_progress = response.as_ref().is_ok_and(|bytes| {
                            serde_json::from_slice::<Progress>(bytes)
                                .is_ok_and(|p| p.progress <= 100)
                        });
                        if is_progress {
                            updates += 1;
                            if updates > 128 {
                                let _ = tx.send(Err(Error::Protocol));
                                break 'requests;
                            }
                            if tx.send(response).is_err() {
                                break 'requests;
                            }
                            continue;
                        }
                        let failed = response.is_err();
                        if tx.send(response).is_err() || failed {
                            break 'requests;
                        }
                        break;
                    }
                }
            })
            .map_err(|_| Error::Launch)?;
        let hello: Hello = session.call("hello", HelloParams::V1)?;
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
        self.call_with_limit_and_progress(method, params, None, |_| {})
    }

    pub fn call_with_limit<T: Serialize, R: DeserializeOwned>(
        &mut self,
        method: &str,
        params: T,
        limit: Duration,
    ) -> Result<R> {
        self.call_with_limit_and_progress(method, params, Some(limit), |_| {})
    }

    pub fn take_detail(&mut self) -> Option<String> {
        self.last_detail.take()
    }

    pub fn call_with_progress<T: Serialize, R: DeserializeOwned>(
        &mut self,
        method: &str,
        params: T,
        on_progress: impl FnMut(u8),
    ) -> Result<R> {
        self.call_with_limit_and_progress(method, params, None, on_progress)
    }

    fn call_with_limit_and_progress<T: Serialize, R: DeserializeOwned>(
        &mut self,
        method: &str,
        params: T,
        limit_override: Option<Duration>,
        mut on_progress: impl FnMut(u8),
    ) -> Result<R> {
        self.last_detail = None;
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
        let limit = limit_override.unwrap_or_else(|| match method {
            "qualify_load" => Duration::from_secs(130),
            "qualify_unload" => Duration::from_secs(40),
            _ => self.timeout,
        });
        let limit = if let Some(end) = self.expires {
            limit.min(
                end.checked_duration_since(std::time::Instant::now())
                    .ok_or(Error::Timeout)?,
            )
        } else {
            limit
        };
        if self.closing.load(Ordering::Acquire) {
            return Err(Error::Blocked);
        }
        self.requests.send(body).map_err(|_| Error::Disconnected)?;
        // A qualification load can nominally wait 130 seconds. A blocking
        // worker must release the owned child when the serving scope ends,
        // even when the plugin never acknowledges an ambiguous operation.
        let deadline = std::time::Instant::now() + limit;
        let bytes = loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() || self.closing.load(Ordering::Acquire) {
                return Err(Error::Timeout);
            }
            match self
                .replies
                .recv_timeout(remaining.min(Duration::from_millis(100)))
            {
                Ok(result) => {
                    let bytes = result?;
                    if let Ok(update) = serde_json::from_slice::<Progress>(&bytes)
                        && update.id == self.id
                        && update.progress <= 100
                    {
                        on_progress(update.progress);
                        continue;
                    }
                    break bytes;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Error::Disconnected),
            }
        };
        if let Ok(reply) = serde_json::from_slice::<Success>(&bytes) {
            if reply.id == self.id {
                return serde_json::from_str(reply.result.get()).map_err(|_| Error::Protocol);
            }
        } else if let Ok(reply) = serde_json::from_slice::<Failure>(&bytes)
            && reply.id == self.id
            && reply.error == "rejected"
        {
            self.last_detail = reply.detail.as_deref().and_then(sanitize_detail);
            return Err(Error::Rejected);
        }
        Err(Error::Protocol)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_detail_strips_control_and_non_ascii_and_bounds_length() {
        assert_eq!(sanitize_detail("   \r\n\t  "), None);
        assert_eq!(
            sanitize_detail("  prediction\tconfig\ndrift\x00\x1b[31m  (10 vs 9)\u{2603} "),
            Some("prediction config drift[31m (10 vs 9)".into())
        );
        let long = "a".repeat(MAX_DETAIL_LEN + 20);
        let bounded = sanitize_detail(&long).unwrap();
        assert_eq!(bounded.len(), MAX_DETAIL_LEN);
        assert!(bounded.ends_with("..."));
    }

    #[test]
    fn failure_frame_accepts_optional_detail_only() {
        let plain: Failure = serde_json::from_str(r#"{"id":3,"error":"rejected"}"#).unwrap();
        assert_eq!(plain.id, 3);
        assert_eq!(plain.error, "rejected");
        assert_eq!(plain.detail, None);

        let detailed: Failure = serde_json::from_str(
            r#"{"id":4,"error":"rejected","detail":"prediction config drift"}"#,
        )
        .unwrap();
        assert_eq!(detailed.detail.as_deref(), Some("prediction config drift"));

        assert!(
            serde_json::from_str::<Failure>(
                r#"{"id":5,"error":"rejected","detail":"ok","extra":1}"#
            )
            .is_err()
        );
    }
}

//! Per-generation local control. Pipe names are discovery hints, never credentials.
use crate::{Error, Result, scheduler::Scheduler};
use serde::{Deserialize, Serialize};
use std::{
    net::SocketAddr,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions},
    time::timeout,
};
use windows_sys::Win32::{
    Foundation::{ERROR_PIPE_BUSY, FILETIME, HANDLE, WAIT_OBJECT_0},
    Security::*,
    System::{Console::*, Pipes::*, Threading::*},
};

const PREFIX: &str = "ModelRelay-v1-";
const ROOT: &str = r"\\.\pipe\";
pub(crate) const DRAIN: Duration = Duration::from_secs(10);
static INTERRUPTED: AtomicBool = AtomicBool::new(false);
unsafe extern "system" fn interrupt(event: u32) -> i32 {
    if event != CTRL_C_EVENT {
        return 0;
    }
    INTERRUPTED.store(true, Ordering::Release);
    1
}
pub(crate) fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::Acquire)
}

struct Handler;
impl Drop for Handler {
    fn drop(&mut self) {
        // SAFETY: unregister the same static callback.
        unsafe {
            SetConsoleCtrlHandler(Some(interrupt), 0);
        }
    }
}

// TOKEN_USER includes a pointer into its own buffer. Compare while both buffers
// remain at their original addresses, aligned for the pointer and inline SID.
fn user(process: HANDLE, storage: &mut [usize; 128]) -> Result<()> {
    let mut token = std::ptr::null_mut();
    let mut len = 0;
    // SAFETY: valid output pointers and byte capacity. Adopt the returned token once.
    unsafe {
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return Err(Error::Unverified);
        }
        let token = OwnedHandle::from_raw_handle(token);
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            storage.as_mut_ptr().cast(),
            std::mem::size_of_val(storage) as u32,
            &mut len,
        ) == 0
        {
            return Err(Error::Unverified);
        }
    }
    Ok(())
}
pub(crate) fn generation(process: HANDLE, pid: u32) -> Result<String> {
    let [mut start, mut end, mut kernel, mut cpu] = [FILETIME::default(); 4];
    // SAFETY: all four outputs are distinct writable FILETIMEs.
    if unsafe { GetProcessTimes(process, &mut start, &mut end, &mut kernel, &mut cpu) } == 0 {
        return Err(Error::Unverified);
    }
    Ok(format!(
        "{pid}-{:08x}{:08x}",
        start.dwHighDateTime, start.dwLowDateTime
    ))
}
pub(crate) fn peer(pipe: HANDLE, server: bool) -> Result<(OwnedHandle, String)> {
    let mut pid = 0;
    // SAFETY: the connected pipe stays open throughout verification. Pin the
    // peer process through the exchange, including the wait for a clean exit.
    unsafe {
        let ok = if server {
            GetNamedPipeServerProcessId(pipe, &mut pid)
        } else {
            GetNamedPipeClientProcessId(pipe, &mut pid)
        };
        if ok == 0 || pid == 0 {
            return Err(Error::Unverified);
        }
    }
    verified_process(pid, &std::env::current_exe().map_err(|_| Error::Path)?)
}

pub(crate) fn verified_process(pid: u32, image: &std::path::Path) -> Result<(OwnedHandle, String)> {
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    let mut ours = [0usize; 128];
    let mut theirs = [0usize; 128];
    // SAFETY: own the opened handle and keep token and path buffers alive.
    unsafe {
        let raw = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        if raw.is_null() {
            return Err(Error::Unverified);
        }
        let handle = OwnedHandle::from_raw_handle(raw);
        user(GetCurrentProcess(), &mut ours)?;
        user(raw, &mut theirs)?;
        let sid = |buf: &[usize; 128]| (*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        if EqualSid(sid(&ours), sid(&theirs)) == 0
            || QueryFullProcessImageNameW(raw, 0, path.as_mut_ptr(), &mut len) == 0
            || !image
                .as_os_str()
                .encode_wide()
                .eq(path[..len as usize].iter().copied())
        {
            return Err(Error::Unverified);
        }
        Ok((handle, generation(raw, pid)?))
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BlockReason {
    StartupResidencyOrJournal,
    QualificationLimit,
    PreparationFailedOrCancelled,
    InferenceFailedOrCancelled,
    QuiescenceUnverified,
    PreparationTimeout,
    FirstBodyTimeout,
    InactivityTimeout,
    AbsoluteInferenceTimeout,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Idle,
    Unloading,
    Loading,
    Verifying,
    PromptProcessing,
    Generating,
    Draining,
}

pub fn format_phase(
    phase: Phase,
    profile: Option<&str>,
    load_progress: Option<u8>,
    phase_chunks: u64,
    elapsed_ms: u64,
    active: usize,
) -> Option<String> {
    let label = match phase {
        Phase::Idle => return None,
        Phase::Unloading => "unloading",
        Phase::Loading => "loading",
        Phase::Verifying => "verifying",
        Phase::PromptProcessing => "prompt processing",
        Phase::Generating => "generating",
        Phase::Draining => "draining",
    };
    let mut text = String::from(label);
    if let Some(p) = profile {
        text.push(' ');
        text.push_str(p);
    }
    if phase == Phase::Loading
        && let Some(pct) = load_progress
    {
        text.push_str(&format!(" {pct}%"));
    }
    let secs = elapsed_ms / 1000;
    if phase == Phase::Generating && phase_chunks > 0 {
        let unit = if phase_chunks == 1 { "chunk" } else { "chunks" };
        if secs > 0 {
            text.push_str(&format!(" ({phase_chunks} {unit}, {secs}s)"));
        } else {
            text.push_str(&format!(" ({phase_chunks} {unit})"));
        }
    } else if secs > 0 {
        text.push_str(&format!(" ({secs}s)"));
    }
    if active > 1 {
        text.push_str(&format!(" [{active} active]"));
    }
    Some(text)
}

#[derive(Serialize, Deserialize)]
pub struct Status {
    #[serde(default)]
    pub diagnostics: String,
    pub run_id: String,
    pub pid: u32,
    pub mode: String,
    pub listener: SocketAddr,
    pub backend: SocketAddr,
    pub desktop_close: bool,
    pub last_verified_profile: Option<String>,
    #[serde(default)]
    pub active_profile: Option<String>,
    #[serde(default)]
    pub phase: Phase,
    #[serde(default)]
    pub load_progress: Option<u8>,
    #[serde(default)]
    pub phase_chunks: u64,
    #[serde(default)]
    pub phase_elapsed_ms: u64,
    #[serde(default)]
    pub short_residency_switches: u64,
    #[serde(default)]
    pub capacity: serde_json::Value,
    pub active: usize,
    pub queued: usize,
    pub blocked: bool,
    pub blocked_reason: Option<BlockReason>,
    pub draining: bool,
}
fn pipe_name(id: &str) -> String {
    format!("{ROOT}{PREFIX}{id}")
}
pub(crate) struct Control {
    pub id: String,
    task: tokio::task::JoinHandle<()>,
    _handler: Handler,
    closing: Arc<AtomicBool>,
}
impl Drop for Control {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
        self.task.abort()
    }
}
impl Control {
    pub fn monitor(&self) -> tokio::task::AbortHandle {
        self.task.abort_handle()
    }
    pub fn failed(&self) -> bool {
        self.task.is_finished()
    }
    pub fn start(s: Arc<Scheduler>, listener: SocketAddr) -> Result<Self> {
        INTERRUPTED.store(false, Ordering::Release);
        // SAFETY: static console callback uses only an atomic store.
        if s.mode() != "operator" && unsafe { SetConsoleCtrlHandler(Some(interrupt), 1) } == 0 {
            return Err(Error::Launch);
        }
        let handler = Handler;
        let pid = std::process::id();
        // SAFETY: borrowed pseudo-handle for this process.
        let id = generation(unsafe { GetCurrentProcess() }, pid)?;
        let name = pipe_name(&id);
        let mut options = ServerOptions::new();
        options.reject_remote_clients(true);
        let mut pipe = options
            .first_pipe_instance(true)
            .create(&name)
            .map_err(|_| Error::Busy)?;
        options.first_pipe_instance(false);
        let run = id.clone();
        let closing = s.closing.clone();
        let slots = Arc::new(tokio::sync::Semaphore::new(8));
        let task = tokio::spawn(async move {
            loop {
                if let Err(error) = pipe.connect().await {
                    // A probing client can close before ConnectNamedPipe runs.
                    if error.raw_os_error()
                        == Some(windows_sys::Win32::Foundation::ERROR_NO_DATA as i32)
                        && pipe.disconnect().is_ok()
                    {
                        continue;
                    }
                    break;
                }
                let Ok(next) = options.create(&name) else {
                    break;
                };
                let mut accepted = std::mem::replace(&mut pipe, next);
                if let Ok(permit) = slots.clone().try_acquire_owned() {
                    let run = run.clone();
                    let s = s.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        let _ = timeout(
                            Duration::from_secs(1),
                            exchange(&mut accepted, &run, &s, listener),
                        )
                        .await;
                    });
                }
            }
        });
        Ok(Self {
            id,
            task,
            _handler: handler,
            closing,
        })
    }
}
async fn exchange(
    pipe: &mut NamedPipeServer,
    id: &str,
    s: &Scheduler,
    listener: SocketAddr,
) -> Result<()> {
    let _client = peer(pipe.as_raw_handle(), false)?;
    let op = pipe.read_u8().await.map_err(|_| Error::Disconnected)?;
    match op {
        0 => (),
        1 => s.drain(),
        2..=5 => {
            if s.closing.load(Ordering::Acquire)
                || s.stats.lock().unwrap().draining
                || s.diagnostics.command(op).is_err()
            {
                // A zero-length response explicitly rejects a diagnostics operation.
                pipe.write_u32(0).await.map_err(|_| Error::Disconnected)?;
                let _ = pipe.read_u8().await;
                return Ok(());
            }
        }
        _ => return Err(Error::Protocol),
    }
    let diagnostics = s.diagnostics.status();
    let snapshot = {
        let m = s.stats.lock().unwrap();
        Status {
            diagnostics,
            run_id: id.into(),
            pid: std::process::id(),
            mode: s.mode().into(),
            listener,
            backend: s.endpoint,
            desktop_close: s.approval.as_ref().is_some_and(|a| a.desktop_close),
            last_verified_profile: m.last_loaded_profile.clone(),
            active_profile: m.active_profile.clone(),
            phase: m.phase,
            load_progress: m.load_progress,
            phase_chunks: m.phase_chunks,
            phase_elapsed_ms: m.phase_elapsed_ms(),
            short_residency_switches: m.short_residency_switches,
            capacity: s.capacity(&m),
            active: m.active,
            queued: m.queued,
            blocked: m.blocked,
            blocked_reason: m.blocked_reason,
            draining: m.draining,
        }
    };
    let bytes = serde_json::to_vec(&snapshot).map_err(|_| Error::Protocol)?;
    pipe.write_u32(bytes.len() as u32)
        .await
        .map_err(|_| Error::Disconnected)?;
    pipe.write_all(&bytes)
        .await
        .map_err(|_| Error::Disconnected)?;
    // Keep the instance open until the reader consumes the response.
    let _ = pipe.read_u8().await;
    Ok(())
}

pub fn runs() -> Result<Vec<String>> {
    let mut ids = Vec::new();
    for entry in std::fs::read_dir(ROOT).map_err(|_| Error::File)? {
        let name = entry.map_err(|_| Error::File)?.file_name();
        if let Some(id) = name.to_str().and_then(|n| n.strip_prefix(PREFIX))
            && let Some((pid, time)) = id.split_once('-')
            && pid.parse::<u32>().is_ok()
            && time.len() == 16
            && time.bytes().all(|b| b.is_ascii_hexdigit())
        {
            ids.push(id.to_owned());
        }
    }
    ids.sort();
    ids.dedup();
    Ok(ids)
}
async fn open_pipe_with_retry(
    target: &str,
) -> Result<tokio::net::windows::named_pipe::NamedPipeClient> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    loop {
        match ClientOptions::new().open(target) {
            Ok(pipe) => return Ok(pipe),
            Err(error)
                if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                    && tokio::time::Instant::now() < deadline =>
            {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            Err(_) => return Err(Error::Disconnected),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Diagnostics {
    Status = 0,
    Standard = 2,
    Detailed = 3,
    Stop = 4,
    Export = 5,
}

pub async fn diagnostics(id: &str, action: Diagnostics) -> Result<Status> {
    let snapshot = send(id, action as u8).await?;
    if snapshot.diagnostics.is_empty() {
        return Err(Error::Unsupported);
    }
    Ok(snapshot)
}

pub async fn request(id: &str, stop: bool) -> Result<Status> {
    send(id, u8::from(stop)).await
}
async fn send(id: &str, op: u8) -> Result<Status> {
    let stop = op == 1;
    if !runs()?.iter().any(|run| run == id) {
        return Err(Error::Unverified);
    }
    let mut pipe = open_pipe_with_retry(&pipe_name(id)).await?;
    let (process, actual) = peer(pipe.as_raw_handle(), true)?;
    if actual != id {
        return Err(Error::Unverified);
    }
    let status = timeout(Duration::from_secs(3), async {
        pipe.write_u8(op).await.map_err(|_| Error::Disconnected)?;
        let len = pipe.read_u32().await.map_err(|_| Error::Disconnected)?;
        if op >= 2 && len == 0 {
            return Err(Error::Rejected);
        }
        if len > 65536 {
            return Err(Error::Protocol);
        }
        let mut bytes = vec![0; len as usize];
        pipe.read_exact(&mut bytes)
            .await
            .map_err(|_| Error::Disconnected)?;
        let status: Status = serde_json::from_slice(&bytes).map_err(|_| Error::Protocol)?;
        if status.run_id != id || (stop && !status.draining) {
            return Err(Error::Unverified);
        }
        Ok(status)
    })
    .await
    .map_err(|_| Error::Timeout)??;
    drop(pipe);
    if stop {
        let wait_ms = if status.mode == "operator" {
            115_000
        } else {
            (DRAIN.as_millis() + 3000) as u32
        };
        tokio::task::spawn_blocking(move || {
            let mut code = 0;
            // SAFETY: wait only on the pinned server handle, never reopen by PID.
            unsafe {
                if WaitForSingleObject(process.as_raw_handle(), wait_ms) != WAIT_OBJECT_0 {
                    return Err(Error::Timeout);
                }
                if GetExitCodeProcess(process.as_raw_handle(), &mut code) == 0 {
                    return Err(Error::Blocked);
                }
                if code == 3 && status.desktop_close {
                    return Err(Error::DesktopClose);
                }
                if code != 0 {
                    return Err(Error::Blocked);
                }
            }
            Ok(())
        })
        .await
        .map_err(|_| Error::Launch)??;
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_pipe_client_retries_and_succeeds() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let name = format!(r"\\.\pipe\ModelRelay-test-busy-{}", std::process::id());
            let mut opts = ServerOptions::new();
            opts.reject_remote_clients(true);
            let mut s1 = opts.first_pipe_instance(true).create(&name).unwrap();
            let server_name = name.clone();
            let server = tokio::spawn(async move {
                s1.connect().await.unwrap();
                let mut s2 = opts
                    .first_pipe_instance(false)
                    .create(&server_name)
                    .unwrap();
                tokio::time::sleep(Duration::from_millis(60)).await;
                let _ = s1.write_u8(1).await;
                s2.connect().await.unwrap();
                let _ = s2.write_u8(2).await;
            });
            let c1 = ClientOptions::new().open(&name).unwrap();
            let mut c2 = open_pipe_with_retry(&name).await.unwrap();
            assert_eq!(c2.read_u8().await.unwrap(), 2);
            drop(c1);
            server.await.unwrap();
        });
    }
}

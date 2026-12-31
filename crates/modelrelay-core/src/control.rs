//! Per-generation local control. Pipe names are discovery hints, never credentials.
use crate::{Error, Result, platform, scheduler::Scheduler};
use serde::{Deserialize, Serialize};
use std::{net::SocketAddr, sync::Arc, time::Duration};

#[cfg(windows)]
use std::{
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    sync::atomic::{AtomicBool, Ordering},
};
#[cfg(windows)]
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions},
    time::timeout,
};
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::{ERROR_PIPE_BUSY, FILETIME, HANDLE, WAIT_OBJECT_0},
    Security::*,
    System::{Console::*, Pipes::*, Threading::*},
};

#[cfg_attr(not(windows), allow(dead_code))]
const PREFIX: &str = "ModelRelay-v1-";
#[cfg(windows)]
const ROOT: &str = r"\\.\pipe\";
pub(crate) const DRAIN: Duration = Duration::from_secs(10);

#[cfg(windows)]
static INTERRUPTED: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
unsafe extern "system" fn interrupt(event: u32) -> i32 {
    if event != CTRL_C_EVENT {
        return 0;
    }
    INTERRUPTED.store(true, Ordering::Release);
    1
}
#[cfg(windows)]
pub(crate) fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::Acquire)
}
#[cfg(not(windows))]
pub(crate) fn interrupted() -> bool {
    false
}

#[cfg(windows)]
struct Handler;
#[cfg(windows)]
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
#[cfg(windows)]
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
#[cfg(windows)]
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
#[cfg_attr(not(windows), allow(dead_code))]
fn allowed_peer_images(current: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Some(name) = current.file_name().and_then(|n| n.to_str()) else {
        return vec![current.to_path_buf()];
    };
    if platform::is_binary_name(name, platform::TRAY_BINARY) {
        // Standalone tray always communicates with its sibling CLI operator binary.
        vec![current.with_file_name(platform::CLI_BINARY)]
    } else if platform::is_binary_name(name, platform::CLI_BINARY) {
        // Operator/CLI communicates with itself or its sibling tray binary.
        vec![
            current.to_path_buf(),
            current.with_file_name(platform::TRAY_BINARY),
        ]
    } else {
        vec![current.to_path_buf()]
    }
}

#[cfg(windows)]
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
    let current = std::env::current_exe().map_err(|_| Error::Path)?;
    let allowed = allowed_peer_images(&current);
    verified_process_any(pid, &allowed)
}

#[cfg(windows)]
pub(crate) fn verified_process(pid: u32, image: &std::path::Path) -> Result<(OwnedHandle, String)> {
    verified_process_any(pid, &[image.to_path_buf()])
}

#[cfg(windows)]
fn verified_process_any(pid: u32, images: &[std::path::PathBuf]) -> Result<(OwnedHandle, String)> {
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
        {
            return Err(Error::Unverified);
        }
        let actual = &path[..len as usize];
        let matched = images
            .iter()
            .any(|img| img.as_os_str().encode_wide().eq(actual.iter().copied()));
        if !matched {
            return Err(Error::Unverified);
        }
        Ok((handle, generation(raw, pid)?))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CancelMode {
    #[default]
    Drain,
    Abort,
}

impl CancelMode {
    pub fn is_default(&self) -> bool {
        matches!(self, Self::Drain)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Drain => "drain",
            Self::Abort => "abort",
        }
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
    CancellationUnverified,
    PreparationTimeout,
    FirstBodyTimeout,
    InactivityTimeout,
    AbsoluteInferenceTimeout,
}

impl BlockReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::StartupResidencyOrJournal => "Startup state unverified",
            Self::QualificationLimit => "Qualification limit reached",
            Self::PreparationFailedOrCancelled => "Model preparation failed",
            Self::InferenceFailedOrCancelled => "Inference failed",
            Self::QuiescenceUnverified => "Idle check failed",
            Self::CancellationUnverified => "Cancellation unverified",
            Self::PreparationTimeout => "Preparation timed out",
            Self::FirstBodyTimeout => "First response timed out",
            Self::InactivityTimeout => "Response stream stalled",
            Self::AbsoluteInferenceTimeout => "Inference time limit exceeded",
        }
    }

    pub fn explanation(self) -> &'static str {
        match self {
            Self::StartupResidencyOrJournal => {
                "The previous run journal did not close cleanly or a model was already loaded on the backend at startup. ModelRelay will not adopt or evict unknown residents."
            }
            Self::QualificationLimit => {
                "This bounded qualification session reached its configured request or time limit and stopped admitting new requests."
            }
            Self::PreparationFailedOrCancelled => {
                "Preparing the backend for the request (verifying residency, unloading, loading, or recording journal state) failed or was cancelled before inference started."
            }
            Self::InferenceFailedOrCancelled => {
                "The upstream inference request failed, returned an invalid or non-200 response, ended without a terminal completion marker, or was interrupted before completion."
            }
            Self::QuiescenceUnverified => {
                "After inference finished, the backend failed post-request verification: the loaded model changed, was not idle, or its live load/prediction configuration drifted from the approved profile."
            }
            Self::CancellationUnverified => {
                "An active request was aborted after client disconnect, but the backend did not reach verified idle state with matching identity and configuration within the bounded settle window."
            }
            Self::PreparationTimeout => {
                "Loading or preparing the target profile exceeded the 300-second preparation deadline, leaving backend state uncertain."
            }
            Self::FirstBodyTimeout => {
                "The backend did not produce valid response progress before the first-body deadline expired (or a disconnected stream failed to finish its initial event)."
            }
            Self::InactivityTimeout => {
                "An active response stream stopped producing progress for 120 seconds, leaving backend completion uncertain."
            }
            Self::AbsoluteInferenceTimeout => {
                "The request exceeded the 3600-second absolute inference limit, leaving backend completion uncertain."
            }
        }
    }

    pub fn next_steps(self) -> &'static str {
        match self {
            Self::StartupResidencyOrJournal => {
                "Stop the relay, inspect runs/ and logs/operator-*.jsonl (or run modelrelay logs), ensure the backend is idle and empty (no loaded models), then Start a fresh run."
            }
            Self::QualificationLimit => {
                "Stop this qualification run when ready; start a fresh run if further work is needed."
            }
            Self::PreparationFailedOrCancelled => {
                "Stop the relay, check logs/operator-*.jsonl (or run modelrelay logs), verify the configured model in relay.json is present on the backend and that the backend is idle and empty (no unexpected resident or conflicting client), then Start again."
            }
            Self::InferenceFailedOrCancelled => {
                "Stop the relay, check backend logs and context/output limits (avoid oversized prompts or malformed responses), verify the backend is idle and empty, then Start again."
            }
            Self::QuiescenceUnverified => {
                "Stop the relay, avoid changing model load/prediction settings in the backend UI while ModelRelay is running, verify the backend is idle and empty, then Start again."
            }
            Self::CancellationUnverified => {
                "Stop the relay, verify the aborted prediction has finished and the backend is idle and empty (no stuck generation or config drift), then Start again."
            }
            Self::PreparationTimeout => {
                "Stop the relay, verify the backend finished or cancelled the load and is idle and empty, then Start again."
            }
            Self::FirstBodyTimeout => {
                "Stop the relay, check backend health/load and prompt size, verify the backend is idle and empty, then Start again."
            }
            Self::InactivityTimeout => {
                "Stop the relay, verify no stuck prediction remains on the backend and that it is idle and empty, then Start again."
            }
            Self::AbsoluteInferenceTimeout => {
                "Stop the relay, verify the backend is idle and empty, then Start again."
            }
        }
    }
}

pub fn truncate_utf16(text: &str, max_units: usize) -> String {
    if text.encode_utf16().count() <= max_units {
        return text.to_owned();
    }
    let keep = max_units.saturating_sub(3);
    let mut out = String::new();
    let mut units = 0usize;
    for ch in text.chars() {
        let len = ch.len_utf16();
        if units + len > keep {
            break;
        }
        out.push(ch);
        units += len;
    }
    let trimmed = out.trim_end();
    if max_units >= 3 {
        format!("{trimmed}...")
    } else {
        trimmed.to_owned()
    }
}

pub fn format_blocked_inline(reason: Option<BlockReason>, detail: Option<&str>) -> String {
    let detail = detail.map(str::trim).filter(|d| !d.is_empty());
    match (reason, detail) {
        (Some(r), Some(d)) => format!(" ({r:?}: {d})"),
        (Some(r), None) => format!(" ({r:?})"),
        (None, Some(d)) => format!(" ({d})"),
        (None, None) => String::new(),
    }
}

pub fn format_blocked_details(reason: Option<BlockReason>, detail: Option<&str>) -> String {
    let reason_line = match reason {
        Some(r) => format!("{} ({r:?})", r.label()),
        None => "Blocked (unspecified)".to_owned(),
    };
    let explanation = reason.map_or(
        "ModelRelay latched its fail-closed safety block because backend ownership, completion, or idle state could not be verified.",
        BlockReason::explanation,
    );
    let next = reason.map_or(
        "Stop the relay, inspect runs/ and logs/operator-*.jsonl (or run modelrelay logs), verify the backend is idle and empty, then Start again.",
        BlockReason::next_steps,
    );
    let mut out = format!("Blocked details:\n  Reason: {reason_line}");
    if let Some(d) = detail.map(str::trim).filter(|d| !d.is_empty()) {
        out.push_str(&format!("\n  Cause: {d}"));
    }
    out.push_str(&format!("\n  What happened: {explanation}"));
    out.push_str(&format!("\n  Next step: {next}"));
    out
}

pub fn format_blocked_provider_message(
    reason: Option<BlockReason>,
    detail: Option<&str>,
) -> String {
    let reason_part = match reason {
        Some(r) => format!("{} ({r:?})", r.label()),
        None => "fail-closed safety block".to_owned(),
    };
    let next = reason.map_or(
        "Stop the relay, inspect runs/ and logs/operator-*.jsonl (or run modelrelay logs), verify the backend is idle and empty, then Start again.",
        BlockReason::next_steps,
    );
    match detail.map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => format!("ModelRelay is blocked: {reason_part} — {d}. Next step: {next}"),
        None => format!("ModelRelay is blocked: {reason_part}. Next step: {next}"),
    }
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
    Cancelling,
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
        Phase::Cancelling => "cancelling",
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Status {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_preset: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub available_presets: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked_detail: Option<String>,
    pub draining: bool,
}
#[cfg(windows)]
fn pipe_name(id: &str) -> String {
    format!("{ROOT}{PREFIX}{id}")
}
#[cfg(windows)]
pub(crate) struct Control {
    pub id: String,
    task: tokio::task::JoinHandle<()>,
    _handler: Handler,
    closing: Arc<AtomicBool>,
}
#[cfg(windows)]
impl Drop for Control {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Release);
        self.task.abort()
    }
}
#[cfg(windows)]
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
#[cfg(windows)]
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
        6 => {
            let len = pipe.read_u16().await.map_err(|_| Error::Disconnected)? as usize;
            if len > 128 {
                return Err(Error::Protocol);
            }
            let mut bytes = [0; 128];
            pipe.read_exact(&mut bytes[..len])
                .await
                .map_err(|_| Error::Disconnected)?;
            let name = std::str::from_utf8(&bytes[..len]).map_err(|_| Error::Protocol)?;
            if s.switch_preset((len != 0).then_some(name)).is_err() {
                pipe.write_u32(0).await.map_err(|_| Error::Disconnected)?;
                let _ = pipe.read_u8().await;
                return Ok(());
            }
        }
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
        let active_preset = s.routing.read().unwrap().active_preset.clone();
        Status {
            active_preset,
            default_preset: s.default_preset.clone(),
            available_presets: s.presets.keys().cloned().collect(),
            version: crate::version::BUILD_VERSION.to_owned(),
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
            blocked_detail: m.blocked_detail.clone(),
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

#[cfg(windows)]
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
#[cfg(windows)]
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

#[cfg(windows)]
pub async fn diagnostics(id: &str, action: Diagnostics) -> Result<Status> {
    let snapshot = send(id, action as u8, "").await?;
    if snapshot.diagnostics.is_empty() {
        return Err(Error::Unsupported);
    }
    Ok(snapshot)
}

#[cfg(windows)]
pub async fn request(id: &str, stop: bool) -> Result<Status> {
    send(id, u8::from(stop), "").await
}
#[cfg(windows)]
pub async fn set_preset(id: &str, preset: Option<&str>) -> Result<Status> {
    if preset.is_some_and(|p| p.is_empty() || p.len() > 128) {
        return Err(Error::Rejected);
    }
    send(id, 6, preset.unwrap_or_default()).await
}

#[cfg(not(windows))]
pub async fn set_preset(_id: &str, _preset: Option<&str>) -> Result<Status> {
    Err(Error::Unsupported)
}

#[cfg(windows)]
async fn send(id: &str, op: u8, preset: &str) -> Result<Status> {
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
        if op == 6 {
            pipe.write_u16(preset.len() as u16)
                .await
                .map_err(|_| Error::Disconnected)?;
            pipe.write_all(preset.as_bytes())
                .await
                .map_err(|_| Error::Disconnected)?;
        }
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

#[cfg(not(windows))]
pub(crate) struct Control {
    pub id: String,
    task: tokio::task::JoinHandle<()>,
}

#[cfg(not(windows))]
impl Drop for Control {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[cfg(not(windows))]
impl Control {
    pub fn monitor(&self) -> tokio::task::AbortHandle {
        self.task.abort_handle()
    }

    pub fn failed(&self) -> bool {
        self.task.is_finished()
    }

    pub fn start(_s: Arc<Scheduler>, _listener: SocketAddr) -> Result<Self> {
        let id = format!("{}-0000000000000000", std::process::id());
        let task = tokio::spawn(std::future::pending::<()>());
        Ok(Self { id, task })
    }
}

#[cfg(not(windows))]
pub fn runs() -> Result<Vec<String>> {
    Ok(Vec::new())
}

#[cfg(not(windows))]
pub async fn diagnostics(_id: &str, _action: Diagnostics) -> Result<Status> {
    Err(Error::Unsupported)
}

#[cfg(not(windows))]
pub async fn request(_id: &str, _stop: bool) -> Result<Status> {
    Err(Error::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_reason_formatting_and_status_json_compatibility() {
        let all = [
            BlockReason::StartupResidencyOrJournal,
            BlockReason::QualificationLimit,
            BlockReason::PreparationFailedOrCancelled,
            BlockReason::InferenceFailedOrCancelled,
            BlockReason::QuiescenceUnverified,
            BlockReason::PreparationTimeout,
            BlockReason::FirstBodyTimeout,
            BlockReason::InactivityTimeout,
            BlockReason::AbsoluteInferenceTimeout,
        ];
        for reason in all {
            assert!(!reason.label().is_empty());
            assert!(!reason.explanation().is_empty());
            assert!(!reason.next_steps().is_empty());
            let lower = format!(
                "{} {} {}",
                reason.label(),
                reason.explanation(),
                reason.next_steps()
            )
            .to_lowercase();
            for vendor in ["lm studio", "qwen", "opencode", "t3"] {
                assert!(!lower.contains(vendor), "vendor leakage: {vendor}");
            }
        }

        let details = format_blocked_details(
            Some(BlockReason::QuiescenceUnverified),
            Some("prediction config drift (10 vs 9 fields): extra llm.prediction.repeatPenalty"),
        );
        assert!(details.contains("Reason: Idle check failed (QuiescenceUnverified)"));
        assert!(details.contains(
            "Cause: prediction config drift (10 vs 9 fields): extra llm.prediction.repeatPenalty"
        ));
        assert!(details.contains("What happened:"));
        assert!(details.contains("Next step:"));

        let no_detail = format_blocked_details(Some(BlockReason::InactivityTimeout), None);
        assert!(!no_detail.contains("Cause:"));
        assert!(no_detail.contains("Response stream stalled (InactivityTimeout)"));

        let provider = format_blocked_provider_message(
            Some(BlockReason::QuiescenceUnverified),
            Some("prediction config drift (10 vs 9 fields): extra llm.prediction.repeatPenalty"),
        );
        assert!(
            provider.contains("ModelRelay is blocked: Idle check failed (QuiescenceUnverified)")
        );
        assert!(provider.contains(
            "prediction config drift (10 vs 9 fields): extra llm.prediction.repeatPenalty"
        ));
        assert!(provider.contains("Next step:"));

        assert_eq!(
            format_blocked_inline(
                Some(BlockReason::QuiescenceUnverified),
                Some("prediction config drift")
            ),
            " (QuiescenceUnverified: prediction config drift)"
        );
        assert_eq!(
            format_blocked_inline(Some(BlockReason::InactivityTimeout), None),
            " (InactivityTimeout)"
        );
        assert_eq!(truncate_utf16("short", 10), "short");
        let cut = truncate_utf16("abcdefghij", 7);
        assert_eq!(cut, "abcd...");
        assert!(cut.encode_utf16().count() <= 7);

        let mut status = Status {
            active_preset: None,
            default_preset: None,
            available_presets: Vec::new(),
            version: crate::version::BUILD_VERSION.to_owned(),
            diagnostics: "off".into(),
            run_id: "1-0000000000000000".into(),
            pid: 1,
            mode: "operator".into(),
            listener: "127.0.0.1:1236".parse().unwrap(),
            backend: "127.0.0.1:1234".parse().unwrap(),
            desktop_close: false,
            last_verified_profile: Some("architect".into()),
            active_profile: None,
            phase: Phase::Idle,
            load_progress: None,
            phase_chunks: 0,
            phase_elapsed_ms: 0,
            short_residency_switches: 0,
            capacity: serde_json::Value::Null,
            active: 0,
            queued: 0,
            blocked: false,
            blocked_reason: None,
            blocked_detail: None,
            draining: false,
        };
        let raw_none = serde_json::to_string(&status).unwrap();
        assert!(!raw_none.contains("blocked_detail"));
        assert!(!raw_none.contains("preset"));
        let decoded: Status = serde_json::from_str(&raw_none).unwrap();
        assert_eq!(decoded.blocked_detail, None);
        assert!(
            decoded.active_preset.is_none()
                && decoded.default_preset.is_none()
                && decoded.available_presets.is_empty()
        );

        status.blocked = true;
        status.blocked_reason = Some(BlockReason::QuiescenceUnverified);
        status.blocked_detail = Some("prediction config drift".into());
        let raw_some = serde_json::to_string(&status).unwrap();
        assert!(raw_some.contains(r#""blocked_detail":"prediction config drift""#));
        let decoded_some: Status = serde_json::from_str(&raw_some).unwrap();
        assert_eq!(
            decoded_some.blocked_detail.as_deref(),
            Some("prediction config drift")
        );
    }

    #[cfg(windows)]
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

    #[test]
    fn sibling_tray_and_cli_peer_images_match_same_directory_only() {
        let base = std::path::Path::new("ModelRelay");
        let tray = base.join(platform::TRAY_BINARY);
        let cli = base.join(platform::CLI_BINARY);
        let other = base.join(format!("other{}", std::env::consts::EXE_SUFFIX));

        assert_eq!(allowed_peer_images(&tray), vec![cli.clone()]);
        assert_eq!(allowed_peer_images(&cli), vec![cli, tray]);
        assert_eq!(allowed_peer_images(&other), vec![other]);
    }
}

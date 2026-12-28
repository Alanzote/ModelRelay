//! Per-supervisor capture. Neither the channel nor the writer accepts arbitrary JSON.
use crate::{
    Error, Result,
    hardware::{self, Monitor},
    scheduler::{Admission, QueueReason},
};
use serde::Serialize;
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{self, Seek, Write},
    os::windows::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

const LIMIT: u64 = 32 * 1024 * 1024;
#[derive(Default)]
pub(crate) struct Recorder(Mutex<Option<Arc<Session>>>);
struct Session {
    start: Instant,
    tx: SyncSender<Event>,
    detailed: bool,
    state: Mutex<State>,
    active: AtomicU64,
    dropped: AtomicU64,
    stop: AtomicBool,
    samples: AtomicU64,
    available: AtomicBool,
    gpu: AtomicBool,
}
#[derive(Default)]
struct State {
    phase: &'static str,
    path: PathBuf,
    sealed: Option<(File, File)>,
}
enum Event {
    Request(Box<Row>),
    Sample(u128, hardware::Sample),
}
impl Drop for Recorder {
    fn drop(&mut self) {
        if let Some(s) = self.0.get_mut().unwrap() {
            s.stop.store(true, Relaxed)
        }
    }
}
impl Recorder {
    pub fn status(&self) -> String {
        let guard = self.0.lock().unwrap();
        let Some(s) = guard.as_ref() else {
            return "off".into();
        };
        let state = s.state.lock().unwrap();
        format!(
            "{} {} dropped={} samples={} hardware={} {}",
            state.phase,
            if s.detailed { "detailed" } else { "standard" },
            s.dropped.load(Relaxed),
            s.samples.load(Relaxed),
            if !s.detailed {
                "off"
            } else if s.available.load(Relaxed) {
                if s.gpu.load(Relaxed) {
                    "available gpu_util=available"
                } else {
                    "available gpu_util=unavailable"
                }
            } else {
                "unavailable or pending"
            },
            state.path.display()
        )
    }
    pub fn command(&self, op: u8) -> Result<()> {
        let mut guard = self.0.lock().unwrap();
        if matches!(op, 2 | 3) {
            if guard.as_ref().is_some_and(|s| {
                !matches!(
                    s.state.lock().unwrap().phase,
                    "stopped" | "exported" | "failed" | "export_failed"
                )
            }) {
                return Err(Error::Busy);
            }
            let (s, rx) = Session::new(op == 3);
            let worker = s.clone();
            thread::Builder::new()
                .spawn(move || {
                    if worker.write(rx).is_err() {
                        worker.stop.store(true, Relaxed);
                        worker.state.lock().unwrap().phase = "failed";
                    }
                })
                .map_err(|_| Error::Launch)?;
            *guard = Some(s);
            return Ok(());
        }
        let s = guard.as_ref().ok_or(Error::Disabled)?;
        let mut state = s.state.lock().unwrap();
        match op {
            4 if matches!(state.phase, "starting" | "recording") => {
                state.phase = "stopping";
                s.stop.store(true, Relaxed);
            }
            5 if matches!(state.phase, "stopped" | "export_failed") && state.sealed.is_some() => {
                let (mut source, lock) = state.sealed.take().unwrap();
                let path = state.path.with_extension("export.jsonl");
                let worker = s.clone();
                state.phase = "exporting";
                if thread::Builder::new()
                    .spawn(move || {
                        let result = (|| -> io::Result<()> {
                            source.rewind()?;
                            let tmp = path.with_extension("tmp");
                            let mut out = File::create_new(&tmp)?;
                            io::copy(&mut source, &mut out)?;
                            out.sync_all()?;
                            drop(out);
                            fs::rename(tmp, &path)
                        })();
                        let mut st = worker.state.lock().unwrap();
                        st.sealed = Some((source, lock));
                        if result.is_ok() {
                            st.phase = "exported";
                            st.path = path
                        } else {
                            st.phase = "export_failed"
                        }
                    })
                    .is_err()
                {
                    state.phase = "failed";
                    return Err(Error::Launch);
                }
            }
            _ => return Err(Error::Busy),
        }
        Ok(())
    }
    pub async fn shutdown(&self) {
        let _ = self.command(4);
        for _ in 0..50 {
            if !self
                .0
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|s| matches!(s.state.lock().unwrap().phase, "stopping" | "exporting"))
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    pub fn begin(
        &self,
        mode: &'static str,
        profile: usize,
        context: u32,
        cap: u32,
        bytes: usize,
        stream: bool,
    ) -> Option<Trace> {
        let s = self.0.lock().unwrap().clone()?;
        if s.state.lock().unwrap().phase != "recording" {
            return None;
        }
        let start_us = s.start.elapsed().as_micros();
        Some(Trace {
            session: s,
            row: Row {
                mode,
                profile,
                context,
                cap,
                bytes,
                stream,
                start_us,
                lifecycle: "not_prepared",
                queue_reason: QueueReason::None,
                outcome: "incomplete",
                ..Default::default()
            },
            first_tool: None,
            last: None,
        })
    }
}
impl Session {
    fn new(detailed: bool) -> (Arc<Self>, Receiver<Event>) {
        let (tx, rx) = mpsc::sync_channel(256);
        let s = Arc::new(Self {
            start: Instant::now(),
            tx,
            detailed,
            state: Mutex::new(State {
                phase: "starting",
                ..Default::default()
            }),
            active: 0.into(),
            dropped: 0.into(),
            stop: false.into(),
            samples: 0.into(),
            available: false.into(),
            gpu: false.into(),
        });
        (s, rx)
    }

    fn send(&self, event: Event) {
        if self.stop.load(Relaxed) {
            return;
        }
        if self.tx.try_send(event).is_err() {
            self.dropped.fetch_add(1, Relaxed);
        }
    }
    fn sample_once(&self, monitor: &mut impl Monitor) {
        if self.active.load(Relaxed) > 0 {
            let t = self.start.elapsed().as_micros();
            let sample = monitor.sample();
            self.available.store(sample.available(), Relaxed);
            self.gpu.store(sample.gpu_pct.is_some(), Relaxed);
            self.samples.fetch_add(1, Relaxed);
            self.send(Event::Sample(t, sample));
        }
    }
    fn sample(&self, mut monitor: impl Monitor) {
        while !self.stop.load(Relaxed) {
            self.sample_once(&mut monitor);
            thread::sleep(Duration::from_millis(250))
        }
    }
    fn write(self: &Arc<Self>, rx: Receiver<Event>) -> io::Result<()> {
        let base = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?);
        if !base.is_absolute() || base.to_string_lossy().starts_with(r"\\") {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let dir = base.join("ModelRelay/diagnostics-v1");
        fs::create_dir_all(&dir)?;
        let mut slots = (0..8)
            .map(|i| dir.join(format!("session-{i}.jsonl")))
            .collect::<Vec<_>>();
        slots.sort_by_key(|p| p.metadata().and_then(|m| m.modified()).ok());
        let (path, lock) = slots
            .into_iter()
            .find_map(|p| {
                if p.with_extension("new").exists() {
                    return None;
                }
                File::options()
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .share_mode(0)
                    .open(p.with_extension("lock"))
                    .ok()
                    .map(|lock| (p, lock))
            })
            .ok_or(io::ErrorKind::WouldBlock)?;
        let tmp = path.with_extension("new");
        let mut f = File::options()
            .read(true)
            .write(true)
            .share_mode(5) // FILE_SHARE_READ | FILE_SHARE_DELETE, deny external writes
            .create_new(true)
            .open(&tmp)?;
        let epoch = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_micros()
            .saturating_sub(self.start.elapsed().as_micros());
        let header = SessionHeader {
            schema: 1,
            relay: crate::version::BUILD_VERSION,
            start_unix_us: epoch,
            detailed: self.detailed,
            logical_cpus: thread::available_parallelism().ok(),
        };
        f.write_all(&serde_json::to_vec(&header)?)?;
        writeln!(f)?;
        fs::rename(tmp, &path)?;
        if self.detailed {
            let s = self.clone();
            // A stalled driver must not accumulate worker threads across sessions.
            static POLLING: AtomicBool = AtomicBool::new(false);
            for _ in 0..30 {
                if !POLLING.load(Relaxed) || self.stop.load(Relaxed) {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            if !self.stop.load(Relaxed)
                && !POLLING.swap(true, Relaxed)
                && thread::Builder::new()
                    .spawn(move || {
                        #[cfg(windows)]
                        s.sample(modelrelay_monitor_windows::open());
                        POLLING.store(false, Relaxed);
                    })
                    .is_err()
            {
                POLLING.store(false, Relaxed)
            }
        }
        {
            let mut state = self.state.lock().unwrap();
            state.path = path;
            if state.phase == "starting" {
                state.phase = "recording"
            }
        }
        let mut counts = [0u64; 4];
        let mut requests = 0u64;
        let mut samples = 0u64;
        let mut incomplete = 0u64;
        let mut total_queue = 0u128;
        let mut total_prepare = 0u128;
        let mut longest_gap = None;
        let mut capped = false;
        loop {
            let event = if self.stop.load(Relaxed) {
                match rx.try_recv() {
                    Ok(e) => e,
                    Err(_) => break,
                }
            } else {
                match rx.recv_timeout(Duration::from_millis(40)) {
                    Ok(e) => e,
                    Err(_) => continue,
                }
            };
            if capped {
                self.dropped.fetch_add(1, Relaxed);
                continue;
            }
            match event {
                Event::Request(row) => {
                    requests += 1;
                    total_queue += row.queue_us.unwrap_or_default();
                    total_prepare += row.prepare_us.unwrap_or_default();
                    longest_gap = longest_gap.max(row.max_gap_us);
                    incomplete += u64::from(row.outcome != "completed");
                    if let Some(index) = ["startup", "transition", "reload", "reuse"]
                        .iter()
                        .position(|x| *x == row.lifecycle)
                    {
                        counts[index] += 1
                    }
                    f.write_all(&serde_json::to_vec(&row)?)?;
                    writeln!(f)?;
                }
                Event::Sample(at, sample) => {
                    samples += 1;
                    f.write_all(&serde_json::to_vec(&SampleLine { at_us: at, sample })?)?;
                    writeln!(f)?;
                }
            }
            if f.stream_position()? >= LIMIT {
                capped = true;
                self.stop.store(true, Relaxed);
                self.state.lock().unwrap().phase = "stopping"
            }
        }
        let summary = SessionSummaryLine {
            summary: SessionSummary {
                total_queue_us: total_queue,
                total_prepare_us: total_prepare,
                longest_gap_us: longest_gap,
                requests,
                incomplete,
                samples,
                startup: counts[0],
                transition: counts[1],
                reload: counts[2],
                reuse: counts[3],
                dropped: self.dropped.load(Relaxed),
                capped,
                active_at_stop: self.active.load(Relaxed),
                duration_us: self.start.elapsed().as_micros(),
            },
        };
        f.write_all(&serde_json::to_vec(&summary)?)?;
        writeln!(f)?;
        f.sync_all()?;
        let mut state = self.state.lock().unwrap();
        state.sealed = Some((f, lock));
        state.phase = "stopped";
        Ok(())
    }
}
#[derive(Serialize)]
struct SessionHeader {
    schema: u32,
    relay: &'static str,
    start_unix_us: u128,
    detailed: bool,
    logical_cpus: Option<std::num::NonZeroUsize>,
}

#[derive(Serialize)]
struct SampleLine {
    at_us: u128,
    sample: hardware::Sample,
}

#[derive(Serialize)]
struct SessionSummary {
    total_queue_us: u128,
    total_prepare_us: u128,
    longest_gap_us: Option<u128>,
    requests: u64,
    incomplete: u64,
    samples: u64,
    startup: u64,
    transition: u64,
    reload: u64,
    reuse: u64,
    dropped: u64,
    capped: bool,
    active_at_stop: u64,
    duration_us: u128,
}

#[derive(Serialize)]
struct SessionSummaryLine {
    summary: SessionSummary,
}

#[derive(Default, Serialize)]
struct Row {
    mode: &'static str,
    profile: usize,
    context: u32,
    cap: u32,
    bytes: usize,
    messages: Option<usize>,
    stream: bool,
    start_us: u128,
    queue_us: Option<u128>,
    prepare_us: Option<u128>,
    load_us: Option<u128>,
    unload_us: Option<u128>,
    active_slots: usize,
    peak_active: usize,
    reserved_kv_tokens: u64,
    queue_reason: QueueReason,
    lifecycle: &'static str,
    sent_us: Option<u128>,
    http: Option<u16>,
    first_frame_us: Option<u128>,
    first_text_us: Option<u128>,
    first_reasoning_us: Option<u128>,
    last_frame_us: Option<u128>,
    frames: u64,
    max_gap_us: Option<u128>,
    max_gap_start_us: Option<u128>,
    end_us: u128,
    outcome: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    cancel_mode: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cancel_settle_us: Option<u128>,
    prompt_tokens: Option<u64>,
    cached_tokens: Option<u64>,
    completion_tokens: Option<u64>,
    engine_prompt_tps: Option<f64>,
    engine_generation_tps: Option<f64>,
    estimated_uncached_tps: Option<f64>,
    estimated_generation_tps: Option<f64>,
}
pub(crate) struct Trace {
    session: Arc<Session>,
    row: Row,
    first_tool: Option<u128>,
    last: Option<u128>,
}
impl Trace {
    fn now(&self) -> u128 {
        self.session.start.elapsed().as_micros()
    }
    pub fn count_messages(raw: &str) -> Option<usize> {
        // Count without allocating a vector proportional to the number of messages.
        struct Count;
        impl<'de> serde::de::Visitor<'de> for Count {
            type Value = usize;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an array")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> std::result::Result<usize, A::Error> {
                let mut count = 0;
                while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {
                    count += 1
                }
                Ok(count)
            }
        }
        serde::Deserializer::deserialize_seq(&mut serde_json::Deserializer::from_str(raw), Count)
            .ok()
    }
    pub fn messages(&mut self, n: Option<usize>) {
        self.row.messages = n;
    }
    pub fn admitted(&mut self, m: &Admission) {
        self.session.active.fetch_add(1, Relaxed);
        self.row.queue_us = Some(self.now() - self.row.start_us);
        self.row.active_slots = m.active_slots;
        self.row.peak_active = m.peak_active;
        self.row.reserved_kv_tokens = m.reserved_kv_tokens;
        self.row.queue_reason = m.queue_reason;
    }
    pub fn prepared(&mut self, m: &Admission, success: bool) {
        self.row.prepare_us = Some(self.now() - self.row.start_us - self.row.queue_us.unwrap());
        self.row.load_us = Some(m.load_us);
        self.row.unload_us = Some(m.unload_us);
        self.row.lifecycle = if success { m.lifecycle } else { "failed" };
    }
    pub fn sent(&mut self) {
        self.row.sent_us = Some(self.now())
    }
    pub fn response(&mut self, status: u16) {
        self.row.http = Some(status)
    }
    pub fn frame(&mut self) {
        let now = self.now();
        let r = &mut self.row;
        r.first_frame_us.get_or_insert(now);
        if let Some(last) = r.last_frame_us.replace(now)
            && r.max_gap_us.is_none_or(|gap| now - last > gap)
        {
            r.max_gap_start_us = Some(last);
            r.max_gap_us = Some(now - last)
        }
        r.frames += 1;
    }
    pub fn observe(&mut self, v: &Value) {
        let now = self.row.last_frame_us.unwrap_or_else(|| self.now());
        let r = &mut self.row;
        let choice = &v["choices"][0];
        let delta = if r.stream {
            &choice["delta"]
        } else {
            &choice["message"]
        };
        let present = |key: &str| delta[key].as_str().is_some_and(|s| !s.is_empty());
        if present("content") {
            r.first_text_us.get_or_insert(now);
            self.last = Some(now)
        }
        if present("reasoning_content") || present("reasoning") {
            r.first_reasoning_us.get_or_insert(now);
            self.last = Some(now)
        }
        if present("refusal")
            || delta["tool_calls"]
                .as_array()
                .is_some_and(|v| !v.is_empty())
            || delta["function_call"].is_object()
        {
            self.first_tool.get_or_insert(now);
            self.last = Some(now)
        }
        let usage = &v["usage"];
        r.prompt_tokens = usage["prompt_tokens"].as_u64().or(r.prompt_tokens);
        r.completion_tokens = usage["completion_tokens"].as_u64().or(r.completion_tokens);
        r.cached_tokens = usage["prompt_tokens_details"]["cached_tokens"]
            .as_u64()
            .or(r.cached_tokens);
        let rate = |name: &str| v["timings"][name].as_f64().filter(|n| *n > 0.);
        r.engine_prompt_tps = rate("prompt_per_second").or(r.engine_prompt_tps);
        r.engine_generation_tps = rate("predicted_per_second").or(r.engine_generation_tps);
    }
    pub fn finish(&mut self, canceled: bool) {
        self.row.outcome = if canceled {
            "canceled"
        } else if self.row.http == Some(200) {
            "completed"
        } else {
            "http_error"
        };
        if canceled && self.row.cancel_mode.is_none() {
            self.row.cancel_mode = Some(if self.row.sent_us.is_none() {
                "pre_dispatch"
            } else {
                "drain"
            });
        }
    }
    pub fn finish_aborted(&mut self, mode: &'static str, settle_us: u128) {
        self.row.outcome = "canceled";
        self.row.cancel_mode = Some(mode);
        self.row.cancel_settle_us = Some(settle_us);
    }
}
impl Drop for Trace {
    fn drop(&mut self) {
        self.row.end_us = self.now();
        let r = &mut self.row;

        if r.stream
            && r.outcome == "completed"
            && let Some(first) = r
                .first_text_us
                .into_iter()
                .chain(r.first_reasoning_us)
                .chain(self.first_tool)
                .min()
        {
            if let (Some(p), Some(c), Some(sent)) = (r.prompt_tokens, r.cached_tokens, r.sent_us)
                && p > c
                && first > sent
            {
                r.estimated_uncached_tps = Some((p - c) as f64 * 1e6 / (first - sent) as f64);
            }
            if let (Some(n), Some(last)) = (r.completion_tokens, self.last)
                && last > first
                && n > 1
            {
                r.estimated_generation_tps = Some((n - 1) as f64 * 1e6 / (last - first) as f64);
            }
        }
        if r.queue_us.is_some() {
            self.session.active.fetch_sub(1, Relaxed);
        }
        self.session
            .send(Event::Request(Box::new(std::mem::take(r))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    struct Fake;
    impl Monitor for Fake {
        fn sample(&mut self) -> hardware::Sample {
            hardware::Sample {
                pcie_rx_kb_s: Some(123),
                ..Default::default()
            }
        }
    }
    fn fixture() -> (Recorder, Arc<Session>, Receiver<Event>) {
        let (s, rx) = Session::new(true);
        s.state.lock().unwrap().phase = "recording";
        (Recorder(Mutex::new(Some(s.clone()))), s, rx)
    }
    #[test]
    fn detailed_only_samples_admitted_work() {
        let (rec, s, rx) = fixture();
        let mut t = rec.begin("simulation", 0, 4096, 32, 128, true).unwrap();
        s.sample_once(&mut Fake);
        assert!(rx.try_recv().is_err());
        t.admitted(&Admission::default());
        s.sample_once(&mut Fake);
        drop(t);
        s.sample_once(&mut Fake);
        let Event::Sample(at, sample) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(sample.pcie_rx_kb_s, Some(123));
        assert_eq!(sample.gpu_pct, None);
        let Event::Request(row) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert!((row.start_us..=row.end_us).contains(&at));
        assert_eq!(row.outcome, "incomplete");
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn stalled_writer_never_waits_or_grows() {
        let (_rec, s, rx) = fixture();
        let start = Instant::now();
        for _ in 0..10000 {
            s.send(Event::Sample(0, Default::default()))
        }
        assert_eq!(s.dropped.load(Relaxed), 10000 - 256);
        assert_eq!(rx.try_iter().count(), 256);
        assert!(start.elapsed() < Duration::from_secs(2));
        drop(rx);
        s.send(Event::Sample(0, Default::default()));
        assert_eq!(s.dropped.load(Relaxed), 10001 - 256);
    }
    #[test]
    fn numeric_projection_and_estimates() {
        let (rec, _s, rx) = fixture();
        let mut t = rec.begin("simulation", 0, 4096, 32, 128, true).unwrap();
        t.messages(Trace::count_messages(
            r#"[{"content":"PRIVATE"},{"arguments":"PRIVATE"}]"#,
        ));
        let mut m = Admission::default();
        t.admitted(&m);
        m.lifecycle = "reload";
        t.prepared(&m, true);
        t.response(200);
        t.row.sent_us = Some(100);
        t.row.last_frame_us = Some(1100);
        t.observe(&json!({"choices":[{"delta":{"reasoning_content":"PRIVATE"}}]}));
        t.row.last_frame_us = Some(3100);
        t.observe(&json!({"choices":[{"delta":{"content":"PRIVATE","tool_calls":[{"arguments":"PRIVATE"}]}}],
            "usage":{"prompt_tokens":13,"completion_tokens":3,"prompt_tokens_details":{"cached_tokens":3},"untrusted":"PRIVATE"},
            "timings":{"prompt_per_second":1234,"predicted_per_second":"PRIVATE"}}));
        t.finish(false);
        drop(t);
        let Event::Request(r) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(r.lifecycle, "reload");
        assert_eq!(r.messages, Some(2));
        assert_eq!(r.first_reasoning_us, Some(1100));
        assert_eq!(r.first_text_us, Some(3100));
        assert_eq!(r.engine_prompt_tps, Some(1234.));
        assert_eq!(r.engine_generation_tps, None);
        assert_eq!(r.estimated_uncached_tps, Some(10000.));
        assert_eq!(r.estimated_generation_tps, Some(1000.));
        assert!(!serde_json::to_string(&r).unwrap().contains("PRIVATE"));
    }
    #[test]
    fn tool_call_deltas_advance_generation_window() {
        let (rec, _s, rx) = fixture();
        let mut t = rec.begin("operator", 1, 131072, 16384, 4096, true).unwrap();
        t.admitted(&Admission::default());
        t.prepared(&Admission::default(), true);
        t.response(200);
        t.row.sent_us = Some(1000);
        t.row.last_frame_us = Some(2000);
        t.observe(&json!({"choices":[{"delta":{"reasoning_content":"PRIVATE"}}]}));
        t.row.last_frame_us = Some(4000);
        t.observe(&json!({"choices":[{"delta":{"reasoning_content":"PRIVATE"}}]}));
        t.row.last_frame_us = Some(7000);
        t.observe(&json!({"choices":[{"delta":{"tool_calls":[{"id":"PRIVATE_ID","function":{"arguments":"PRIVATE_ARG"}}]}}]}));
        t.row.last_frame_us = Some(12000);
        t.observe(&json!({"choices":[{"delta":{"tool_calls":[{"function":{"arguments":"PRIVATE_TAIL"}}]}}],
            "usage":{"prompt_tokens":100,"completion_tokens":101}}));
        t.finish(false);
        drop(t);
        let Event::Request(r) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(r.first_reasoning_us, Some(2000));
        assert_eq!(r.first_text_us, None);
        // 100 intervals over 10,000 us (2000 -> 12000), not 2000 -> 4000.
        assert_eq!(r.estimated_generation_tps, Some(10000.));
        assert!(!serde_json::to_string(&r).unwrap().contains("PRIVATE"));

        // Pure tool-call stream without reasoning or content also computes a valid rate.
        let mut t2 = rec.begin("operator", 1, 131072, 16384, 4096, true).unwrap();
        t2.admitted(&Admission::default());
        t2.prepared(&Admission::default(), true);
        t2.response(200);
        t2.row.sent_us = Some(500);
        t2.row.last_frame_us = Some(1500);
        t2.observe(&json!({"choices":[{"delta":{"tool_calls":[{"id":"PRIVATE"}]}}]}));
        t2.row.last_frame_us = Some(6500);
        t2.observe(
            &json!({"choices":[{"delta":{"tool_calls":[{"function":{"arguments":"PRIVATE"}}]}}],
            "usage":{"prompt_tokens":50,"completion_tokens":51}}),
        );
        t2.finish(false);
        drop(t2);
        let Event::Request(r2) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(r2.first_reasoning_us, None);
        assert_eq!(r2.first_text_us, None);
        assert_eq!(r2.estimated_generation_tps, Some(10000.));
        assert!(!serde_json::to_string(&r2).unwrap().contains("PRIVATE"));
    }

    #[test]
    fn aborted_cancellation_records_mode_and_settle_us_without_content() {
        let (rec, _s, rx) = fixture();
        let mut t = rec.begin("operator", 1, 196608, 24576, 2048, true).unwrap();
        t.admitted(&Admission::default());
        t.prepared(&Admission::default(), true);
        t.sent();
        t.response(200);
        t.finish_aborted("abort_streaming", 145_000);
        drop(t);
        let Event::Request(r) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(r.outcome, "canceled");
        assert_eq!(r.cancel_mode, Some("abort_streaming"));
        assert_eq!(r.cancel_settle_us, Some(145_000));
    }
}

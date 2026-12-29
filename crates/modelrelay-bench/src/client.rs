//! Dual-protocol loopback HTTP inference client for `modelrelay-bench`:
//! - Universal OpenAI-compatible streaming `POST /v1/chat/completions` (`stream: true`, `include_usage: true`)
//! - Exact token-ID `POST /tokenize` + `POST /completion` SSE when raw-engine advertises `exact_token_eval`
//!
//! All requests target strictly loopback (`127.0.0.1` / `::1`) unless explicitly authorized on a
//! configured remote backend endpoint, use deterministic synthetic payloads (zero user data),
//! and obey cooperative cancellation.
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{Method, Request, Response, Uri, body::Incoming, client::conn::http1};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::net::TcpStream;

#[derive(Clone, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
    pub fn from_arc(flag: Arc<AtomicBool>) -> Self {
        Self(flag)
    }
}

#[derive(Clone, Debug)]
pub struct RequestMeasurement {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cache_tokens: u64,
    pub start_s: f64,
    pub first_s: f64,
    pub ttft_ms: f64,
    pub wall_ms: f64,
    pub prefill_tps: Option<f64>,
    pub decode_tps: Option<f64>,
}

#[derive(Clone)]
pub struct BenchHttpClient {
    endpoint: SocketAddr,
    api_key: Option<String>,
    origin: Instant,
}

impl BenchHttpClient {
    pub fn new(endpoint: SocketAddr, api_key: Option<String>) -> Self {
        Self {
            endpoint,
            api_key,
            origin: Instant::now(),
        }
    }

    fn build_request(&self, path: &str, body: Vec<u8>) -> Result<Request<Full<Bytes>>, String> {
        let uri: Uri = path
            .parse()
            .map_err(|e| format!("invalid benchmark URI: {e}"))?;
        let mut req = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header("host", self.endpoint.to_string())
            .header("content-type", "application/json")
            .header("connection", "close");
        if let Some(key) = &self.api_key {
            req = req.header("authorization", format!("Bearer {key}"));
        }
        req.body(Full::new(Bytes::from(body)))
            .map_err(|e| format!("failed to build HTTP request: {e}"))
    }

    async fn send_post(
        &self,
        path: &str,
        body: Vec<u8>,
        timeout: Duration,
    ) -> Result<Response<Incoming>, String> {
        let req = self.build_request(path, body)?;
        let stream = tokio::time::timeout(timeout, TcpStream::connect(self.endpoint))
            .await
            .map_err(|_| "HTTP connect timed out".to_owned())?
            .map_err(|e| format!("HTTP connect failed: {e}"))?;
        let _ = stream.set_nodelay(true);
        let (mut sender, conn) = http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|e| format!("HTTP handshake failed: {e}"))?;
        tokio::spawn(async move {
            let _ = conn.await;
        });
        tokio::time::timeout(timeout, sender.send_request(req))
            .await
            .map_err(|_| "HTTP request timed out".to_owned())?
            .map_err(|e| format!("HTTP request failed: {e}"))
    }

    /// Generate deterministic unique synthetic lines calibrated for `target_tokens` tokens.
    pub fn synthetic_text(series: usize, target_tokens: usize) -> String {
        // Each line is roughly ~18-22 tokens (~55 bytes); generate safely over target and trim.
        let lines = (target_tokens / 12).max(16);
        let mut out = String::with_capacity(lines * 56);
        for i in 0..lines {
            use std::fmt::Write;
            let _ = writeln!(
                out,
                "series{series}_item_{i} = ({}, {}, {})",
                i.wrapping_mul(37).wrapping_add(series),
                i % 257,
                (i.wrapping_mul(101)) % 7919
            );
        }
        out
    }

    /// Build exact token-ID banks via raw-engine `POST /tokenize`.
    pub async fn build_token_bank(
        &self,
        series: usize,
        target_tokens: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<u32>, String> {
        if cancel.is_cancelled() {
            return Err("cancelled".into());
        }
        let mut multiplier = 1usize;
        for _ in 0..4 {
            let text = Self::synthetic_text(series, target_tokens * multiplier + 256);
            let payload = serde_json::to_vec(&json!({
                "content": text,
                "add_special": true
            }))
            .map_err(|e| e.to_string())?;
            let resp = self
                .send_post("/tokenize", payload, Duration::from_secs(60))
                .await?;
            if !resp.status().is_success() {
                return Err(format!("tokenizer HTTP {}", resp.status()));
            }
            let bytes = resp
                .into_body()
                .collect()
                .await
                .map_err(|e| format!("tokenize body read failed: {e}"))?
                .to_bytes();
            let parsed: Value =
                serde_json::from_slice(&bytes).map_err(|e| format!("bad tokenize JSON: {e}"))?;
            let tokens: Vec<u32> = parsed["tokens"]
                .as_array()
                .ok_or_else(|| "missing tokens array from /tokenize".to_owned())?
                .iter()
                .filter_map(|v| v.as_u64().and_then(|n| u32::try_from(n).ok()))
                .collect();
            if tokens.len() >= target_tokens {
                return Ok(tokens[..target_tokens].to_vec());
            }
            multiplier = multiplier.saturating_mul(2);
        }
        Err(format!(
            "tokenizer returned fewer than {target_tokens} synthetic tokens"
        ))
    }

    /// Measure one exact token-ID request via `POST /completion` (parity with `prefill.py`/`parallel_compare.py`).
    pub async fn measure_exact_completion(
        &self,
        token_ids: &[u32],
        n_predict: u32,
        cache_prompt: bool,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<RequestMeasurement, String> {
        if cancel.is_cancelled() {
            return Err("cancelled".into());
        }
        let payload = serde_json::to_vec(&json!({
            "prompt": token_ids,
            "n_predict": n_predict,
            "seed": 42,
            "temperature": 0,
            "stream": true,
            "cache_prompt": cache_prompt,
            "ignore_eos": true
        }))
        .map_err(|e| e.to_string())?;

        let started = Instant::now();
        let start_s = started.duration_since(self.origin).as_secs_f64();
        let resp = self.send_post("/completion", payload, timeout).await?;
        if !resp.status().is_success() {
            return Err(format!("completion HTTP {}", resp.status()));
        }

        let mut body = resp.into_body();
        let mut buf = Vec::new();
        let mut first_token: Option<Instant> = None;
        let mut timings: Option<Value> = None;
        let mut saw_chunks = 0u64;

        let deadline = started + timeout;
        while let Some(frame_res) = tokio::time::timeout(
            deadline.saturating_duration_since(Instant::now()),
            body.frame(),
        )
        .await
        .map_err(|_| "completion stream timed out".to_owned())?
        {
            if cancel.is_cancelled() {
                return Err("cancelled".into());
            }
            let frame = frame_res.map_err(|e| format!("completion stream error: {e}"))?;
            let Some(data) = frame.data_ref() else {
                continue;
            };
            buf.extend_from_slice(data);
            while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = buf.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&line_bytes);
                let trimmed = line.trim();
                let Some(rest) = trimmed.strip_prefix("data:") else {
                    continue;
                };
                let payload_str = rest.trim();
                if payload_str.is_empty() || payload_str == "[DONE]" {
                    continue;
                }
                let ev: Value = serde_json::from_str(payload_str)
                    .map_err(|_| "malformed SSE JSON from /completion".to_owned())?;
                if ev.get("error").is_some() {
                    return Err("engine returned stream error".into());
                }
                if ev
                    .get("content")
                    .and_then(Value::as_str)
                    .is_some_and(|s| !s.is_empty())
                {
                    if first_token.is_none() {
                        first_token = Some(Instant::now());
                    }
                    saw_chunks += 1;
                }
                if ev.get("stop") == Some(&Value::Bool(true)) {
                    if ev.get("truncated") == Some(&Value::Bool(true)) {
                        return Err("completion stream truncated".into());
                    }
                    timings = ev.get("timings").cloned();
                }
            }
        }

        let end = Instant::now();
        let wall_ms = end.duration_since(started).as_secs_f64() * 1000.0;
        let first_inst = first_token.unwrap_or(end);
        let ttft_ms = first_inst.duration_since(started).as_secs_f64() * 1000.0;
        let first_s = first_inst.duration_since(self.origin).as_secs_f64();

        let (prompt_tokens, completion_tokens, cache_tokens, prefill_tps, decode_tps) =
            if let Some(t) = timings {
                let p_n = t["prompt_n"].as_u64().unwrap_or(token_ids.len() as u64);
                let c_n = t["predicted_n"]
                    .as_u64()
                    .unwrap_or(u64::from(n_predict).max(saw_chunks));
                let cache_n = t["cache_n"].as_u64().unwrap_or(0);
                let p_tps = t["prompt_per_second"].as_f64().filter(|v| v.is_finite());
                let d_tps = t["predicted_per_second"].as_f64().filter(|v| v.is_finite());
                (p_n, c_n, cache_n, p_tps, d_tps)
            } else {
                let gen_s = end.duration_since(first_inst).as_secs_f64();
                let d_tps = (gen_s > 0.0).then_some(f64::from(n_predict) / gen_s);
                let p_tps =
                    (ttft_ms > 0.0).then_some((token_ids.len() as f64) / (ttft_ms / 1000.0));
                (
                    token_ids.len() as u64,
                    u64::from(n_predict),
                    0,
                    p_tps,
                    d_tps,
                )
            };

        Ok(RequestMeasurement {
            prompt_tokens,
            completion_tokens,
            cache_tokens,
            start_s,
            first_s,
            ttft_ms: round2(ttft_ms),
            wall_ms: round2(wall_ms),
            prefill_tps: prefill_tps.map(round2),
            decode_tps: decode_tps.map(round2),
        })
    }

    /// Universal OpenAI-compatible streaming `POST /v1/chat/completions` measurement.
    pub async fn measure_chat_completion(
        &self,
        model_id: &str,
        prompt_text: &str,
        max_tokens: u32,
        timeout: Duration,
        cancel: &CancelToken,
    ) -> Result<RequestMeasurement, String> {
        if cancel.is_cancelled() {
            return Err("cancelled".into());
        }
        let payload = serde_json::to_vec(&json!({
            "model": model_id,
            "messages": [
                {"role": "system", "content": "You are a deterministic benchmark responder. Reply concisely."},
                {"role": "user", "content": prompt_text}
            ],
            "max_tokens": max_tokens,
            "temperature": 0,
            "seed": 42,
            "stream": true,
            "stream_options": {"include_usage": true}
        }))
        .map_err(|e| e.to_string())?;

        let started = Instant::now();
        let start_s = started.duration_since(self.origin).as_secs_f64();
        let resp = self
            .send_post("/v1/chat/completions", payload, timeout)
            .await?;
        if !resp.status().is_success() {
            return Err(format!("chat completion HTTP {}", resp.status()));
        }

        let mut body = resp.into_body();
        let mut buf = Vec::new();
        let mut first_token: Option<Instant> = None;
        let mut prompt_tokens: Option<u64> = None;
        let mut completion_tokens: Option<u64> = None;
        let mut engine_prefill_tps: Option<f64> = None;
        let mut engine_decode_tps: Option<f64> = None;
        let mut delta_chunks = 0u64;

        let deadline = started + timeout;
        while let Some(frame_res) = tokio::time::timeout(
            deadline.saturating_duration_since(Instant::now()),
            body.frame(),
        )
        .await
        .map_err(|_| "chat stream timed out".to_owned())?
        {
            if cancel.is_cancelled() {
                return Err("cancelled".into());
            }
            let frame = frame_res.map_err(|e| format!("chat stream error: {e}"))?;
            let Some(data) = frame.data_ref() else {
                continue;
            };
            buf.extend_from_slice(data);
            while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
                let line_bytes: Vec<u8> = buf.drain(..=pos).collect();
                let line = String::from_utf8_lossy(&line_bytes);
                let trimmed = line.trim();
                let Some(rest) = trimmed.strip_prefix("data:") else {
                    continue;
                };
                let payload_str = rest.trim();
                if payload_str.is_empty() || payload_str == "[DONE]" {
                    continue;
                }
                let ev: Value = serde_json::from_str(payload_str)
                    .map_err(|_| "malformed SSE JSON from /v1/chat/completions".to_owned())?;
                if ev.get("error").is_some() {
                    return Err("chat stream returned error object".into());
                }
                if let Some(choices) = ev.get("choices").and_then(Value::as_array) {
                    for ch in choices {
                        let delta = &ch["delta"];
                        let has_content = delta["content"].as_str().is_some_and(|s| !s.is_empty())
                            || delta["reasoning_content"]
                                .as_str()
                                .is_some_and(|s| !s.is_empty());
                        if has_content {
                            if first_token.is_none() {
                                first_token = Some(Instant::now());
                            }
                            delta_chunks += 1;
                        }
                    }
                }
                if let Some(usage) = ev.get("usage").and_then(Value::as_object) {
                    if let Some(pt) = usage.get("prompt_tokens").and_then(Value::as_u64) {
                        prompt_tokens = Some(pt);
                    }
                    if let Some(ct) = usage.get("completion_tokens").and_then(Value::as_u64) {
                        completion_tokens = Some(ct);
                    }
                }
                if let Some(t) = ev.get("timings").and_then(Value::as_object) {
                    if let Some(v) = t.get("prompt_per_second").and_then(Value::as_f64)
                        && v.is_finite()
                    {
                        engine_prefill_tps = Some(v);
                    }
                    if let Some(v) = t.get("predicted_per_second").and_then(Value::as_f64)
                        && v.is_finite()
                    {
                        engine_decode_tps = Some(v);
                    }
                }
            }
        }

        let end = Instant::now();
        let wall_ms = end.duration_since(started).as_secs_f64() * 1000.0;
        let first_inst = first_token.unwrap_or(end);
        let ttft_ms = first_inst.duration_since(started).as_secs_f64() * 1000.0;
        let first_s = first_inst.duration_since(self.origin).as_secs_f64();

        let p_tok = prompt_tokens.unwrap_or((prompt_text.len() / 3).max(1) as u64);
        let c_tok = completion_tokens.unwrap_or(delta_chunks.max(1));
        let gen_s = end.duration_since(first_inst).as_secs_f64();
        let prefill_tps = engine_prefill_tps
            .or_else(|| (ttft_ms > 0.0).then_some((p_tok as f64) / (ttft_ms / 1000.0)));
        let decode_tps = engine_decode_tps
            .or_else(|| (gen_s > 0.0 && c_tok > 0).then_some((c_tok as f64) / gen_s));

        Ok(RequestMeasurement {
            prompt_tokens: p_tok,
            completion_tokens: c_tok,
            cache_tokens: 0,
            start_s,
            first_s,
            ttft_ms: round2(ttft_ms),
            wall_ms: round2(wall_ms),
            prefill_tps: prefill_tps.map(round2),
            decode_tps: decode_tps.map(round2),
        })
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

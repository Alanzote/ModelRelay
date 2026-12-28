//! Capability-gated raw engine benchmark discovery & isolated process host for LM Studio's
//! installed `llama.cpp` runtimes (`raw_engine_benchmark` capability).
//!
//! Strictly hardware- and model-agnostic: discovers runtimes and local GGUF models dynamically
//! from read-only LM Studio directories (never touching private databases) or explicit overrides,
//! maps canonical LM Studio load settings into `llama-server.exe` CLI flags, verifies loaded CUDA
//! DLLs on Windows, and kills/reaps only its own child process on stop or drop.
use crate::Profile;
use modelrelay_plugin_sdk::backend::{
    AppliedReply, RawEngineDiscoverParams, RawEngineDiscoverReply, RawEngineModelInfo,
    RawEngineRuntimeInfo, RawEngineStartParams, RawEngineStartReply, RawEngineStopParams,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File},
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use super::lifecycle::detail;

const MAX_SCAN_DEPTH: usize = 6;
const MAX_MODELS: usize = 256;
const MAX_RUNTIMES: usize = 64;

const SWEEPABLE_KEYS: &[&str] = &[
    "llm.load.contextLength",
    "llm.load.numParallelSessions",
    "llm.load.useUnifiedKvCache",
    "llm.load.numCpuExpertLayersRatio",
    "llm.load.llama.cpuThreadPoolSize",
    "llm.load.llama.tryMmap",
    "llm.load.llama.keepModelInMemory",
    "llm.load.speculativeDecoding.draftMtp",
    "llm.load.llama.argumentsOverride",
];

struct ActiveChild {
    session_id: String,
    child: Child,
    temp_dir: PathBuf,
}

impl Drop for ActiveChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.temp_dir);
    }
}

#[derive(Default)]
pub(super) struct RawEngineManager {
    active: Option<ActiveChild>,
    next_session: u64,
}

impl RawEngineManager {
    pub(super) fn handle(
        &mut self,
        method: &str,
        raw: &str,
        req_id: u64,
        output: &mut impl Write,
    ) -> Option<Result<Value, Option<String>>> {
        match method {
            "raw_engine_discover" => Some(self.discover(raw)),
            "raw_engine_start" => Some(self.start(raw, req_id, output)),
            "raw_engine_stop" => Some(self.stop(raw)),
            _ => None,
        }
    }

    fn discover(&self, raw: &str) -> Result<Value, Option<String>> {
        let params: RawEngineDiscoverParams = serde_json::from_str(raw).map_err(|_| None)?;
        let reply = discover_assets(&params)?;
        serde_json::to_value(reply).map_err(|_| None)
    }

    fn stop(&mut self, raw: &str) -> Result<Value, Option<String>> {
        let params: RawEngineStopParams = serde_json::from_str(raw).map_err(|_| None)?;
        match self.active.as_ref() {
            Some(active) if active.session_id == params.session_id => {
                self.active = None;
                serde_json::to_value(AppliedReply { applied: true }).map_err(|_| None)
            }
            _ => Err(detail("unknown raw engine benchmark session")),
        }
    }

    fn start(
        &mut self,
        raw: &str,
        req_id: u64,
        output: &mut impl Write,
    ) -> Result<Value, Option<String>> {
        if self.active.is_some() {
            return Err(detail("raw engine benchmark session already active"));
        }
        let params: RawEngineStartParams = serde_json::from_str(raw).map_err(|_| None)?;
        if params.runtime_id.trim().is_empty() || params.model_id.trim().is_empty() {
            return Err(detail("runtime_id and model_id are required"));
        }
        let validate_json = serde_json::json!({
            "model": params.model_id,
            "context": params.context,
            "max_parallel": params.max_parallel,
            "unified_kv_cache": params.unified_kv_cache,
            "settings": params.settings,
        })
        .to_string();
        let profile = Profile::parse(&validate_json)
            .ok_or_else(|| detail("invalid profile settings for raw engine"))?;
        super::adapter::validate_structural(&profile).map_err(detail)?;

        let discover_params = RawEngineDiscoverParams {
            runtime_dir: params.runtime_dir.clone(),
            model_path: params.model_path.clone(),
        };
        let rt_list = scan_runtimes(discover_params.runtime_dir.as_deref())?;
        let rt = rt_list
            .into_iter()
            .find(|r| r.info.id == params.runtime_id)
            .ok_or_else(|| detail("requested raw engine runtime not found"))?;
        let models = scan_models(discover_params.model_path.as_deref())?;
        let model = models
            .into_iter()
            .find(|m| m.id == params.model_id || m.primary_path == params.model_id)
            .ok_or_else(|| detail("requested local GGUF model not found"))?;

        let port = pick_ephemeral_port().ok_or_else(|| detail("failed to bind loopback port"))?;
        let api_key = super::wire::random_hex() + &super::wire::random_hex();
        self.next_session = self.next_session.saturating_add(1);
        let session_id = format!("raw-{}-{}", super::wire::random_hex(), self.next_session);
        let temp_dir = env::temp_dir().join(format!(
            "modelrelay-raw-{}-{}",
            std::process::id(),
            session_id
        ));
        fs::create_dir_all(&temp_dir).map_err(|_| detail("failed to create temp session dir"))?;

        let key_file = temp_dir.join("api.key");
        fs::write(&key_file, format!("{api_key}\n"))
            .map_err(|_| detail("failed to write ephemeral api key"))?;

        let template_file = extract_chat_template(&profile).and_then(|tmpl| {
            let p = temp_dir.join("template.jinja");
            fs::write(&p, tmpl.as_bytes()).ok().map(|()| p)
        });

        let (cli_args, sanitized_flags) = build_llama_args(
            &profile,
            params.context,
            params.max_parallel,
            params.unified_kv_cache,
            port,
            &key_file,
            Path::new(&model.primary_path),
            model.mmproj_path.as_deref().map(Path::new),
            template_file.as_deref(),
        )?;

        let mut cmd = Command::new(&rt.exe_path);
        cmd.args(&cli_args)
            .current_dir(&temp_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        apply_sanitized_env(&mut cmd, rt.vendor_dir.as_deref());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
        }

        let started = Instant::now();
        let child = match cmd.spawn() {
            Ok(c) => c,
            Err(_) => {
                let _ = fs::remove_dir_all(&temp_dir);
                return Err(detail("failed to spawn raw engine process"));
            }
        };
        let mut active = ActiveChild {
            session_id: session_id.clone(),
            child,
            temp_dir,
        };

        let timeout = Duration::from_millis(params.timeout_ms.clamp(5_000, 900_000));
        let deadline = started + timeout;
        let mut last_pct: u8 = 0;
        loop {
            match active.child.try_wait() {
                Ok(Some(status)) => {
                    let code = status.code().unwrap_or(-1);
                    return Err(detail(format!(
                        "raw engine exited during load (code {code})"
                    )));
                }
                Ok(None) => {}
                Err(_) => return Err(detail("failed to poll raw engine child")),
            }
            if probe_health(port, &api_key) {
                break;
            }
            if Instant::now() >= deadline {
                return Err(detail("raw engine load timed out"));
            }
            let elapsed_ms = started.elapsed().as_millis() as u64;
            let pct = ((elapsed_ms.saturating_mul(95)) / (timeout.as_millis() as u64).max(1))
                .min(95) as u8;
            if pct > last_pct {
                let _ = crate::framing::progress(output, req_id, pct);
                last_pct = pct;
            }
            std::thread::sleep(Duration::from_millis(250));
        }

        let load_ms = started.elapsed().as_millis() as u64;
        let verified_modules = verify_cuda_modules(
            active.child.id(),
            &rt.info.variant,
            rt.exe_path.parent(),
            rt.vendor_dir.as_deref(),
        )?;

        if active.child.try_wait().ok().flatten().is_some() {
            return Err(detail("raw engine exited after health check"));
        }

        let _ = crate::framing::progress(output, req_id, 100);
        let endpoint = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
        self.active = Some(active);

        serde_json::to_value(RawEngineStartReply {
            session_id,
            endpoint,
            api_key: Some(api_key),
            load_ms,
            exact_token_eval: rt.info.exact_token_eval,
            verified_modules,
            resolved_flags: sanitized_flags,
        })
        .map_err(|_| None)
    }
}

struct DiscoveredRuntime {
    info: RawEngineRuntimeInfo,
    exe_path: PathBuf,
    vendor_dir: Option<PathBuf>,
}

fn is_reparse_or_symlink(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return true;
    };
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    false
}

fn lmstudio_home() -> Option<PathBuf> {
    if let Some(custom) = env::var_os("LMSTUDIO_HOME") {
        let p = PathBuf::from(custom);
        if p.is_dir() && !is_reparse_or_symlink(&p) {
            return Some(p);
        }
    }
    let home = env::var_os("USERPROFILE")
        .or_else(|| env::var_os("HOME"))
        .map(PathBuf::from)?;
    let candidate = home.join(".lmstudio");
    if candidate.is_dir() && !is_reparse_or_symlink(&candidate) {
        Some(candidate)
    } else {
        None
    }
}

fn discover_assets(
    params: &RawEngineDiscoverParams,
) -> Result<RawEngineDiscoverReply, Option<String>> {
    let runtimes = scan_runtimes(params.runtime_dir.as_deref())?
        .into_iter()
        .map(|r| r.info)
        .collect();
    let models = scan_models(params.model_path.as_deref())?;
    Ok(RawEngineDiscoverReply {
        runtimes,
        models,
        sweepable_keys: SWEEPABLE_KEYS.iter().map(|s| (*s).to_owned()).collect(),
    })
}

fn parse_runtime_folder_name(name: &str) -> Option<(String, String)> {
    // Examples:
    //   llama.cpp-win-x86_64-nvidia-cuda-avx2-2.90.0
    //   llama.cpp-win-x86_64-nvidia-cuda12-avx2-2.90.0
    //   llama.cpp-win-x86_64-vulkan-avx2-2.90.0
    //   llama.cpp-win-x86_64-cpu-avx2-2.90.0
    if !name.starts_with("llama.cpp-") {
        return None;
    }
    let parts: Vec<&str> = name.split('-').collect();
    if parts.len() < 3 {
        return None;
    }
    let version = (*parts.last()?).to_owned();
    let variant = parts
        .iter()
        .find(|p| p.starts_with("cuda") || **p == "vulkan" || **p == "rocm" || **p == "cpu")
        .map(|v| {
            if *v == "cuda" {
                "cuda11".to_owned()
            } else {
                (*v).to_owned()
            }
        })
        .unwrap_or_else(|| "default".to_owned());
    Some((version, variant))
}

fn vendor_dir_for(backends_root: &Path, variant: &str) -> Option<PathBuf> {
    let vendor_key = if variant == "cuda11" { "cuda" } else { variant };
    let candidate = backends_root
        .join("vendor")
        .join(format!("win-llama-{vendor_key}-vendor-v2"));
    if candidate.is_dir() && !is_reparse_or_symlink(&candidate) {
        return Some(candidate);
    }
    let alt = backends_root
        .join("vendor")
        .join(format!("win-llama-{vendor_key}-vendor"));
    if alt.is_dir() && !is_reparse_or_symlink(&alt) {
        return Some(alt);
    }
    None
}

fn apply_sanitized_env(cmd: &mut Command, vendor_dir: Option<&Path>) {
    let mut env_map: BTreeMap<String, String> = env::vars()
        .filter(|(k, _)| {
            let up = k.to_ascii_uppercase();
            !up.starts_with("LLAMA_")
                && !up.starts_with("GGML_")
                && !up.starts_with("CUDA_")
                && !up.starts_with("HF_")
        })
        .collect();
    if let Some(vendor) = vendor_dir {
        let sep = if cfg!(windows) { ";" } else { ":" };
        let existing = env_map
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
            .map(|(k, v)| (k.clone(), v.clone()));
        let (path_key, new_path) = match existing {
            Some((k, old)) => (k, format!("{}{sep}{old}", vendor.display())),
            None => ("PATH".to_owned(), vendor.display().to_string()),
        };
        env_map.insert(path_key, new_path);
    }
    cmd.env_clear();
    for (k, v) in env_map {
        cmd.env(k, v);
    }
}

fn probe_engine_version(exe: &Path, vendor_dir: Option<&Path>) -> String {
    let mut cmd = Command::new(exe);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_sanitized_env(&mut cmd, vendor_dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let Ok(out) = cmd.output() else {
        return String::new();
    };
    let combined = if out.stdout.is_empty() {
        String::from_utf8_lossy(&out.stderr).into_owned()
    } else {
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    combined
        .lines()
        .find(|l| !l.trim().is_empty())
        .map(|l| l.trim().chars().take(160).collect())
        .unwrap_or_default()
}

fn scan_runtimes(explicit_dir: Option<&str>) -> Result<Vec<DiscoveredRuntime>, Option<String>> {
    let base = match explicit_dir {
        Some(dir) => {
            let p = PathBuf::from(dir);
            if !p.is_dir() || is_reparse_or_symlink(&p) {
                return Err(detail("invalid runtime_dir"));
            }
            p
        }
        None => match lmstudio_home().map(|h| h.join("extensions").join("backends")) {
            Some(p) if p.is_dir() && !is_reparse_or_symlink(&p) => p,
            _ => return Ok(Vec::new()),
        },
    };
    let mut found = Vec::new();
    let entries = fs::read_dir(&base).map_err(|_| detail("cannot read runtime directory"))?;
    for entry in entries.flatten() {
        if found.len() >= MAX_RUNTIMES {
            break;
        }
        let path = entry.path();
        if !path.is_dir() || is_reparse_or_symlink(&path) {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some((version, variant)) = parse_runtime_folder_name(name) else {
            continue;
        };
        let exe_name = if cfg!(windows) {
            "llama-server.exe"
        } else {
            "llama-server"
        };
        let exe = path.join(exe_name);
        if !exe.is_file() || is_reparse_or_symlink(&exe) {
            continue;
        }
        let vendor = vendor_dir_for(&base, &variant);
        let Ok(exe_sha256) = sha256_file(&exe) else {
            continue;
        };
        let build = probe_engine_version(&exe, vendor.as_deref());
        let id = format!("llama.cpp-{version}-{variant}");
        found.push(DiscoveredRuntime {
            info: RawEngineRuntimeInfo {
                id,
                version,
                variant,
                build,
                exe_sha256,
                exact_token_eval: true,
            },
            exe_path: exe,
            vendor_dir: vendor,
        });
    }
    found.sort_by(|a, b| a.info.id.cmp(&b.info.id));
    Ok(found)
}

fn read_lmstudio_downloads_dir() -> Option<PathBuf> {
    let settings_path = lmstudio_home()?.join("settings.json");
    if !settings_path.is_file() || is_reparse_or_symlink(&settings_path) {
        return None;
    }
    let meta = fs::metadata(&settings_path).ok()?;
    if meta.len() > 2 * 1024 * 1024 {
        return None;
    }
    let raw = fs::read_to_string(&settings_path).ok()?;
    let val: Value = serde_json::from_str(&raw).ok()?;
    let dir = val
        .get("downloadsFolder")
        .or_else(|| val.get("downloadsDirectory"))
        .and_then(Value::as_str)?;
    let p = PathBuf::from(dir);
    (p.is_dir() && !is_reparse_or_symlink(&p)).then_some(p)
}

fn default_model_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut seen = BTreeSet::new();
    let mut push = |p: PathBuf| {
        if p.is_dir() && !is_reparse_or_symlink(&p) && seen.insert(p.clone()) {
            roots.push(p);
        }
    };
    if let Some(dl) = read_lmstudio_downloads_dir() {
        push(dl);
    }
    if let Some(home) = lmstudio_home() {
        push(home.join("models"));
    }
    if let Some(user) = env::var_os("USERPROFILE").or_else(|| env::var_os("HOME")) {
        let u = PathBuf::from(user);
        push(u.join(".cache").join("lm-studio").join("models"));
    }
    roots
}

fn is_mmproj_file(name_lower: &str) -> bool {
    name_lower.contains("mmproj") && name_lower.ends_with(".gguf")
}

/// Parse `foo-00001-of-00002.gguf` -> `("foo", 1, 2)`.
fn parse_shard_name(name: &str) -> Option<(String, u32, u32)> {
    let stem = name.strip_suffix(".gguf")?;
    let (prefix, total_s) = stem.rsplit_once("-of-")?;
    let (base, idx_s) = prefix.rsplit_once('-')?;
    let idx: u32 = idx_s.parse().ok()?;
    let total: u32 = total_s.parse().ok()?;
    if idx >= 1 && total >= idx && !base.is_empty() {
        Some((base.to_owned(), idx, total))
    } else {
        None
    }
}

fn scan_models(explicit_path: Option<&str>) -> Result<Vec<RawEngineModelInfo>, Option<String>> {
    let mut models = Vec::new();
    if let Some(explicit) = explicit_path {
        let p = PathBuf::from(explicit);
        if is_reparse_or_symlink(&p) {
            return Err(detail("model_path cannot be a symlink or reparse point"));
        }
        if p.is_file() {
            let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
                return Err(detail("invalid model_path"));
            };
            if !name.to_ascii_lowercase().ends_with(".gguf") {
                return Err(detail("model_path file must be a .gguf file"));
            }
            let parent = p.parent().unwrap_or_else(|| Path::new("."));
            let mmproj = find_sibling_mmproj(parent);
            let bytes = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            let stem = name.strip_suffix(".gguf").unwrap_or(name).to_owned();
            models.push(RawEngineModelInfo {
                id: stem.clone(),
                display_name: stem,
                primary_path: p.display().to_string(),
                shard_count: 1,
                total_bytes: bytes,
                mmproj_path: mmproj.map(|m| m.display().to_string()),
                model_sha256_prefix: sha256_file_prefix(&p, 65_536).ok(),
            });
            return Ok(models);
        }
        if !p.is_dir() {
            return Err(detail("model_path not found"));
        }
        collect_models_in_dir(&p, &p, 0, &mut models);
        models.sort_by(|a, b| a.id.cmp(&b.id));
        return Ok(models);
    }

    for root in default_model_roots() {
        collect_models_in_dir(&root, &root, 0, &mut models);
        if models.len() >= MAX_MODELS {
            break;
        }
    }
    models.sort_by(|a, b| a.id.cmp(&b.id));
    models.dedup_by(|a, b| a.primary_path == b.primary_path);
    Ok(models)
}

fn find_sibling_mmproj(dir: &Path) -> Option<PathBuf> {
    let mut matches: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && !is_reparse_or_symlink(p)
                && p.file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|n| is_mmproj_file(&n.to_ascii_lowercase()))
        })
        .collect();
    matches.sort();
    matches.into_iter().next()
}

fn collect_models_in_dir(root: &Path, dir: &Path, depth: usize, out: &mut Vec<RawEngineModelInfo>) {
    if depth > MAX_SCAN_DEPTH || out.len() >= MAX_MODELS {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut subdirs = Vec::new();
    let mut ggufs = Vec::new();
    let mut mmproj: Option<PathBuf> = None;

    for entry in entries.flatten() {
        let p = entry.path();
        if is_reparse_or_symlink(&p) {
            continue;
        }
        if p.is_dir() {
            subdirs.push(p);
        } else if p.is_file()
            && let Some(name) = p.file_name().and_then(|s| s.to_str())
        {
            let lower = name.to_ascii_lowercase();
            if is_mmproj_file(&lower) {
                if mmproj.is_none() {
                    mmproj = Some(p);
                }
            } else if lower.ends_with(".gguf") {
                ggufs.push((name.to_owned(), p));
            }
        }
    }

    // Group multi-shard GGUF files by stem while preserving single-file GGUFs.
    let mut shards: BTreeMap<String, Vec<(u32, u32, PathBuf)>> = BTreeMap::new();
    let mut singles = Vec::new();
    for (name, path) in ggufs {
        if let Some((base, idx, total)) = parse_shard_name(&name) {
            shards.entry(base).or_default().push((idx, total, path));
        } else {
            singles.push((name, path));
        }
    }

    let rel_prefix = dir
        .strip_prefix(root)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();

    for (base, mut parts) in shards {
        if out.len() >= MAX_MODELS {
            return;
        }
        parts.sort_by_key(|(idx, _, _)| *idx);
        let Some((first_idx, expected_total, first_path)) = parts.first() else {
            continue;
        };
        if *first_idx != 1 || parts.len() as u32 != *expected_total {
            continue;
        }
        let total_bytes: u64 = parts
            .iter()
            .map(|(_, _, p)| fs::metadata(p).map(|m| m.len()).unwrap_or(0))
            .sum();
        let id = if rel_prefix.is_empty() {
            base.clone()
        } else {
            format!("{rel_prefix}/{base}")
        };
        out.push(RawEngineModelInfo {
            id,
            display_name: base,
            primary_path: first_path.display().to_string(),
            shard_count: *expected_total,
            total_bytes,
            mmproj_path: mmproj.as_ref().map(|m| m.display().to_string()),
            model_sha256_prefix: sha256_file_prefix(first_path, 65_536).ok(),
        });
    }

    for (name, path) in singles {
        if out.len() >= MAX_MODELS {
            return;
        }
        let stem = name.strip_suffix(".gguf").unwrap_or(&name).to_owned();
        let id = if rel_prefix.is_empty() {
            stem.clone()
        } else {
            format!("{rel_prefix}/{stem}")
        };
        let total_bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        out.push(RawEngineModelInfo {
            id,
            display_name: stem,
            primary_path: path.display().to_string(),
            shard_count: 1,
            total_bytes,
            mmproj_path: mmproj.as_ref().map(|m| m.display().to_string()),
            model_sha256_prefix: sha256_file_prefix(&path, 65_536).ok(),
        });
    }

    subdirs.sort();
    for sub in subdirs {
        collect_models_in_dir(root, &sub, depth + 1, out);
    }
}

fn extract_chat_template(profile: &Profile) -> Option<String> {
    profile
        .load
        .get("llm.load.promptTemplate")
        .and_then(|v| v.get("jinjaPromptTemplate"))
        .and_then(|v| v.get("template"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

#[allow(clippy::too_many_arguments)]
fn build_llama_args(
    profile: &Profile,
    context: u32,
    max_parallel: u32,
    unified_kv_cache: bool,
    port: u16,
    key_file: &Path,
    model_path: &Path,
    mmproj_path: Option<&Path>,
    template_file: Option<&Path>,
) -> Result<(Vec<String>, Vec<String>), Option<String>> {
    let mut args = vec![
        "--host".into(),
        "127.0.0.1".into(),
        "--port".into(),
        port.to_string(),
        "--api-key-file".into(),
        key_file.display().to_string(),
        "--model".into(),
        model_path.display().to_string(),
    ];

    let mut sanitized = Vec::new();
    fn push_pair(args: &mut Vec<String>, sanitized: &mut Vec<String>, flag: &str, val: String) {
        args.push(flag.to_owned());
        args.push(val.clone());
        sanitized.push(flag.to_owned());
        sanitized.push(val);
    }
    fn push_flag(args: &mut Vec<String>, sanitized: &mut Vec<String>, flag: &str) {
        args.push(flag.to_owned());
        sanitized.push(flag.to_owned());
    }

    push_pair(&mut args, &mut sanitized, "--ctx-size", context.to_string());
    push_pair(
        &mut args,
        &mut sanitized,
        "--parallel",
        max_parallel.to_string(),
    );
    if unified_kv_cache {
        push_flag(&mut args, &mut sanitized, "--kv-unified");
    }

    push_pair(&mut args, &mut sanitized, "--n-gpu-layers", "999999".into());

    if let Some(ratio) = profile
        .load
        .get("llm.load.numCpuExpertLayersRatio")
        .and_then(Value::as_f64)
    {
        let total_layers = profile
            .load
            .get("llm.load.llama.totalExpertLayers")
            .and_then(Value::as_u64)
            .unwrap_or(41) as f64;
        let cpu_layers = (ratio * total_layers).round().clamp(0.0, total_layers) as u64;
        if cpu_layers > 0 {
            push_pair(
                &mut args,
                &mut sanitized,
                "--n-cpu-moe",
                cpu_layers.to_string(),
            );
        }
    }

    if let Some(threads) = profile
        .load
        .get("llm.load.llama.cpuThreadPoolSize")
        .and_then(Value::as_u64)
    {
        push_pair(&mut args, &mut sanitized, "--threads", threads.to_string());
    }
    if let Some(batch) = profile
        .load
        .get("llm.load.llama.evalBatchSize")
        .and_then(Value::as_u64)
    {
        push_pair(&mut args, &mut sanitized, "--batch-size", batch.to_string());
    }
    if let Some(ubatch) = profile
        .load
        .get("llm.load.llama.physicalBatchSize")
        .and_then(Value::as_u64)
    {
        push_pair(
            &mut args,
            &mut sanitized,
            "--ubatch-size",
            ubatch.to_string(),
        );
    }
    if let Some(ckpts) = profile
        .load
        .get("llm.load.llama.contextCheckpoints")
        .and_then(Value::as_u64)
    {
        push_pair(
            &mut args,
            &mut sanitized,
            "--ctx-checkpoints",
            ckpts.to_string(),
        );
    }
    let extract_kv_quant = |key: &str| -> Option<&str> {
        let v = profile.load.get(key)?;
        if let Some(s) = v.as_str() {
            return Some(s);
        }
        let obj = v.as_object()?;
        if obj.get("checked") == Some(&Value::Bool(true)) {
            obj.get("value").and_then(Value::as_str)
        } else {
            None
        }
    };
    if let Some(k_type) = extract_kv_quant("llm.load.llama.kCacheQuantizationType") {
        push_pair(
            &mut args,
            &mut sanitized,
            "--cache-type-k",
            k_type.to_owned(),
        );
    }
    if let Some(v_type) = extract_kv_quant("llm.load.llama.vCacheQuantizationType") {
        push_pair(
            &mut args,
            &mut sanitized,
            "--cache-type-v",
            v_type.to_owned(),
        );
    }
    if profile.load.get("llm.load.llama.flashAttention") == Some(&Value::Bool(true)) {
        push_pair(&mut args, &mut sanitized, "--flash-attn", "on".into());
    }
    if profile.load.get("llm.load.offloadKVCacheToGpu") == Some(&Value::Bool(true)) {
        push_flag(&mut args, &mut sanitized, "--kv-offload");
    }

    let try_mmap = profile
        .load
        .get("llm.load.llama.tryMmap")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let keep_in_mem = profile
        .load
        .get("llm.load.llama.keepModelInMemory")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let load_mode = match (try_mmap, keep_in_mem) {
        (true, true) => "mmap+mlock",
        (true, false) => "mmap",
        (false, false) => "none",
        (false, true) => return Err(detail("invalid tryMmap=false with keepModelInMemory=true")),
    };
    push_pair(
        &mut args,
        &mut sanitized,
        "--load-mode",
        load_mode.to_owned(),
    );

    if profile.load.get("llm.load.speculativeDecoding.draftMtp") == Some(&Value::Bool(true)) {
        let draft_max = profile
            .load
            .get("llm.load.speculativeDecoding.draftMax")
            .and_then(Value::as_u64)
            .unwrap_or(3)
            .clamp(1, 16);
        push_pair(&mut args, &mut sanitized, "--spec-type", "draft-mtp".into());
        push_pair(
            &mut args,
            &mut sanitized,
            "--spec-draft-n-max",
            draft_max.to_string(),
        );
    }

    let mut disable_mmproj = false;
    if let Some(ov) = profile
        .load
        .get("llm.load.llama.argumentsOverride")
        .and_then(Value::as_object)
        && ov.get("enabled") == Some(&Value::Bool(true))
    {
        if let Some(disabled) = ov.get("disabledParameters").and_then(Value::as_array)
            && disabled.iter().any(|d| d.as_str() == Some("--mmproj"))
        {
            disable_mmproj = true;
        }
        if let Some(overrides) = ov.get("overrideParameters").and_then(Value::as_array) {
            for item in overrides {
                let Some(obj) = item.as_object() else {
                    continue;
                };
                let Some(k) = obj.get("key").and_then(Value::as_str) else {
                    continue;
                };
                let v = obj.get("value").and_then(Value::as_str).unwrap_or("");
                if k == "--no-mmproj" {
                    disable_mmproj = true;
                    continue;
                }
                if v.is_empty() {
                    push_flag(&mut args, &mut sanitized, k);
                } else {
                    push_pair(&mut args, &mut sanitized, k, v.to_owned());
                }
            }
        }
    }

    if disable_mmproj {
        push_flag(&mut args, &mut sanitized, "--no-mmproj");
    } else if let Some(mm) = mmproj_path {
        args.push("--mmproj".into());
        args.push(mm.display().to_string());
        sanitized.push("--mmproj".into());
        sanitized.push("<model-mmproj>".into());
    }

    if let Some(tf) = template_file {
        args.push("--chat-template-file".into());
        args.push(tf.display().to_string());
        push_flag(&mut args, &mut sanitized, "--jinja");
    }

    push_flag(&mut args, &mut sanitized, "--no-webui");
    push_flag(&mut args, &mut sanitized, "--offline");
    push_pair(&mut args, &mut sanitized, "--fit", "off".into());

    Ok((args, sanitized))
}

fn pick_ephemeral_port() -> Option<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    Some(listener.local_addr().ok()?.port())
}

fn probe_health(port: u16, api_key: &str) -> bool {
    let addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(1)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let req = format!(
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {api_key}\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut buf = [0u8; 64];
    let Ok(n) = stream.read(&mut buf) else {
        return false;
    };
    let head = String::from_utf8_lossy(&buf[..n]);
    head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200")
}

#[cfg(windows)]
fn verify_cuda_modules(
    pid: u32,
    variant: &str,
    exe_dir: Option<&Path>,
    vendor_dir: Option<&Path>,
) -> Result<Vec<String>, Option<String>> {
    if !variant.starts_with("cuda") {
        return Ok(Vec::new());
    }
    let modules = enumerate_process_modules_win(pid)?;
    let mut matched = Vec::new();
    for (prefix, expected_dir) in [
        ("ggml-cuda", exe_dir),
        ("cudart64_", vendor_dir),
        ("cublas64_", vendor_dir),
    ] {
        let Some(expected) = expected_dir else {
            continue;
        };
        let found: Vec<&PathBuf> = modules
            .iter()
            .filter(|p| {
                p.file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|n| n.to_ascii_lowercase().starts_with(prefix))
            })
            .collect();
        if found.len() != 1 {
            return Err(detail(format!("unverified CUDA module count for {prefix}")));
        }
        let actual_parent = found[0].parent().and_then(|p| fs::canonicalize(p).ok());
        let expected_canon = fs::canonicalize(expected).ok();
        if actual_parent != expected_canon {
            return Err(detail(format!(
                "CUDA module {prefix} loaded from unexpected folder"
            )));
        }
        if let Some(name) = found[0].file_name().and_then(|s| s.to_str()) {
            matched.push(name.to_owned());
        }
    }
    Ok(matched)
}

#[cfg(not(windows))]
fn verify_cuda_modules(
    _pid: u32,
    _variant: &str,
    _exe_dir: Option<&Path>,
    _vendor_dir: Option<&Path>,
) -> Result<Vec<String>, Option<String>> {
    Ok(Vec::new())
}

#[cfg(windows)]
fn enumerate_process_modules_win(pid: u32) -> Result<Vec<PathBuf>, Option<String>> {
    const TH32CS_SNAPMODULE: u32 = 0x0000_0008;
    const TH32CS_SNAPMODULE32: u32 = 0x0000_0010;
    const INVALID_HANDLE_VALUE: isize = -1;

    #[repr(C)]
    struct ModuleEntry32W {
        dw_size: u32,
        th32_module_id: u32,
        th32_process_id: u32,
        glblcnt_usage: u32,
        proccnt_usage: u32,
        mod_base_addr: *mut u8,
        mod_base_size: u32,
        h_module: isize,
        sz_module: [u16; 256],
        sz_exe_path: [u16; 260],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
        fn Module32FirstW(snapshot: isize, entry: *mut ModuleEntry32W) -> i32;
        fn Module32NextW(snapshot: isize, entry: *mut ModuleEntry32W) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }

    // SAFETY: Standard Win32 Toolhelp32 module snapshot with valid initialized struct size.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid);
        if snap == INVALID_HANDLE_VALUE || snap == 0 {
            return Err(detail("failed to snapshot child modules"));
        }
        let mut entry = ModuleEntry32W {
            dw_size: size_of::<ModuleEntry32W>() as u32,
            th32_module_id: 0,
            th32_process_id: 0,
            glblcnt_usage: 0,
            proccnt_usage: 0,
            mod_base_addr: std::ptr::null_mut(),
            mod_base_size: 0,
            h_module: 0,
            sz_module: [0; 256],
            sz_exe_path: [0; 260],
        };
        let mut out = Vec::new();
        if Module32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry
                    .sz_exe_path
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.sz_exe_path.len());
                out.push(PathBuf::from(String::from_utf16_lossy(
                    &entry.sz_exe_path[..len],
                )));
                if Module32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        Ok(out)
    }
}

fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65_536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finish_hex())
}

fn sha256_file_prefix(path: &Path, max_bytes: usize) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut buf = vec![0u8; max_bytes];
    let n = file.read(&mut buf)?;
    let mut hasher = Sha256::new();
    hasher.update(&buf[..n]);
    Ok(hasher.finish_hex()[..16].to_owned())
}

/// Self-contained RFC 6234 SHA-256 implementation (zero external crates).
struct Sha256 {
    state: [u32; 8],
    len: u64,
    buf: [u8; 64],
    buf_len: usize,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            len: 0,
            buf: [0; 64],
            buf_len: 0,
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (i, chunk) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for (word, k_val) in w.iter().zip(Self::K.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(*k_val)
                .wrapping_add(*word);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (s, v) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.len += data.len() as u64;
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let block: [u8; 64] = data[..64].try_into().unwrap();
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finish_hex(mut self) -> String {
        let bit_len = self.len * 8;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        self.compress(&block);
        let mut out = String::with_capacity(64);
        for word in self.state {
            use std::fmt::Write;
            let _ = write!(out, "{word:08x}");
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sha256_matches_nist_vectors() {
        let mut h = Sha256::new();
        h.update(b"abc");
        assert_eq!(
            h.finish_hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn parses_runtime_names_and_shards() {
        assert_eq!(
            parse_runtime_folder_name("llama.cpp-win-x86_64-nvidia-cuda-avx2-2.90.0"),
            Some(("2.90.0".into(), "cuda11".into()))
        );
        assert_eq!(
            parse_runtime_folder_name("llama.cpp-win-x86_64-nvidia-cuda12-avx2-2.90.0"),
            Some(("2.90.0".into(), "cuda12".into()))
        );
        assert_eq!(
            parse_shard_name("Model-Q6-00001-of-00002.gguf"),
            Some(("Model-Q6".into(), 1, 2))
        );
        assert_eq!(parse_shard_name("single-model.gguf"), None);
    }

    #[test]
    fn scans_synthetic_model_and_runtime_directories() {
        let root = env::temp_dir().join(format!("mr-raw-scan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let model_dir = root.join("models").join("vendor").join("demo");
        fs::create_dir_all(&model_dir).unwrap();
        fs::write(model_dir.join("Demo-00001-of-00002.gguf"), b"shard1").unwrap();
        fs::write(model_dir.join("Demo-00002-of-00002.gguf"), b"shard2").unwrap();
        fs::write(model_dir.join("mmproj-F32.gguf"), b"mmproj").unwrap();

        let models = scan_models(Some(root.join("models").to_str().unwrap())).unwrap();
        assert_eq!(models.len(), 1);
        assert_eq!(models[0].shard_count, 2);
        assert_eq!(models[0].total_bytes, 12);
        assert!(models[0].mmproj_path.as_deref().unwrap().contains("mmproj"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn builds_sanitized_llama_flags_for_mtp_and_nommproj() {
        let profile = Profile::parse(
            &json!({
                "model": "demo",
                "context": 196608,
                "max_parallel": 2,
                "unified_kv_cache": true,
                "settings": {
                    "load": {"fields": [
                        {"key": "llm.load.contextLength", "value": 196608},
                        {"key": "llm.load.numParallelSessions", "value": 2},
                        {"key": "llm.load.useUnifiedKvCache", "value": true},
                        {"key": "llm.load.numCpuExpertLayersRatio", "value": 21.0 / 41.0},
                        {"key": "llm.load.llama.cpuThreadPoolSize", "value": 8},
                        {"key": "llm.load.llama.tryMmap", "value": false},
                        {"key": "llm.load.llama.keepModelInMemory", "value": false},
                        {"key": "llm.load.speculativeDecoding.draftMtp", "value": true},
                        {"key": "llm.load.llama.argumentsOverride", "value": {
                            "enabled": true,
                            "excludeAllConfig": false,
                            "disabledParameters": ["--mmproj"],
                            "overrideParameters": [
                                {"key": "-ot", "value": "per_layer_token_embd=CPU"},
                                {"key": "--no-mmproj", "value": ""}
                            ]
                        }}
                    ]},
                    "prediction": {"fields": [{"key": "llm.prediction.temperature", "value": 0.0}]}
                }
            })
            .to_string(),
        )
        .unwrap();
        let (args, sanitized) = build_llama_args(
            &profile,
            196_608,
            2,
            true,
            18080,
            Path::new("k.txt"),
            Path::new("m.gguf"),
            Some(Path::new("mmproj.gguf")),
            None,
        )
        .unwrap();
        assert!(args.contains(&"--kv-unified".to_owned()));
        assert!(args.contains(&"--no-mmproj".to_owned()));
        assert!(!args.contains(&"--mmproj".to_owned()));
        assert!(args.windows(2).any(|w| w == ["--load-mode", "none"]));
        assert!(args.windows(2).any(|w| w == ["--spec-type", "draft-mtp"]));
        assert!(args.windows(2).any(|w| w == ["--n-cpu-moe", "21"]));
        assert!(!sanitized.iter().any(|s| s.contains("k.txt")));
    }
}

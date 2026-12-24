//! Platform-agnostic transactional provider & MCP configuration manager.
//! All platform-specific JSON schemas and default paths live exclusively inside pinned `provider`
//! plugins (`kind: "provider"`). Core owns link/drift/receipt/backup/rollback safety.
use modelrelay_core::plugin_host::{PluginClient, default_plugins_dir};
use modelrelay_plugin_sdk::{
    EmptyParams,
    provider::{
        ApplyConfigParams, ApplyConfigReply, ConfigLocationReply, ConfigMode, ConfigTarget,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Component, Path, PathBuf, Prefix},
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
};

const LIMIT: u64 = 2_000_000;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Provider,
    Mcp,
    All,
}

impl Target {
    fn to_sdk(self) -> ConfigTarget {
        match self {
            Self::Provider => ConfigTarget::Provider,
            Self::Mcp => ConfigTarget::Mcp,
            Self::All => ConfigTarget::All,
        }
    }
}

#[derive(clap::Args)]
pub struct Options {
    /// Enabled provider plugin ID from plugins/pins.json
    pub plugin: String,
    /// Configuration scope to manage
    #[arg(long, value_enum, default_value = "all")]
    pub target: Target,
    /// Explicit target configuration file path (defaults to plugin-reported location)
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Loopback relay base URL for provider entries
    #[arg(long, default_value = "http://127.0.0.1:1236/v1")]
    pub relay_url: String,
    /// Optional role scope passed to `modelrelay mcp --role <ROLE>`
    #[arg(long)]
    pub mcp_role: Option<String>,
    /// Override plugin directory (defaults to `<modelrelay-dir>/plugins`)
    #[arg(long)]
    pub plugins_dir: Option<PathBuf>,
}

#[derive(clap::Subcommand)]
pub enum Action {
    /// Preview provider/MCP configuration changes without writing
    Plan(Options),
    /// Compare live configuration file against the ownership receipt
    Status(Options),
    /// Install provider/MCP entries without adopting pre-existing ModelRelay keys
    Install(Options),
    /// Update an unchanged owned configuration file
    Update(Options),
    /// Remove ModelRelay entries from an unchanged owned configuration file
    Uninstall(Options),
    /// Undo the latest approved provider configuration transaction
    Rollback(Options),
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
#[serde(deny_unknown_fields)]
struct Document {
    sha256: String,
    text: String,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
#[serde(deny_unknown_fields)]
struct Receipt {
    plugin: String,
    config: PathBuf,
    transaction: u64,
    current: Option<Document>,
    previous: Option<Document>,
    reversible: bool,
}

fn digest(bytes: &[u8]) -> Result<String> {
    modelrelay_core::sha256(bytes).map_err(|_| "SHA-256 failed".into())
}

fn is_hex64(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn safe_rel_path(rel: &str) -> bool {
    !rel.is_empty()
        && rel.is_ascii()
        && !rel.starts_with(['/', '\\'])
        && rel.split(['/', '\\']).all(|seg| {
            !matches!(seg, "" | "." | "..")
                && !seg.contains(':')
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
}

fn check_directory_chain(path: &Path) -> Result<bool> {
    let mut cursor = PathBuf::new();
    for part in path.components() {
        cursor.push(part);
        match part {
            Component::Prefix(p)
                if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) =>
            {
                continue;
            }
            Component::RootDir | Component::Normal(_) => (),
            _ => return Err("expected a local drive path without traversal".into()),
        }
        match fs::symlink_metadata(&cursor) {
            Ok(m) if m.is_dir() && m.file_attributes() & 0x400 == 0 => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            _ => return Err(format!("unsafe directory {}", cursor.display()).into()),
        }
    }
    Ok(true)
}

fn read_regular(path: &Path) -> Result<Option<Document>> {
    let metadata = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    if !metadata.is_file() || metadata.file_attributes() & 0x400 != 0 {
        return Err(format!("unsafe file {}", path.display()).into());
    }
    let file = File::options()
        .read(true)
        .share_mode(1)
        .custom_flags(0x00200000)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: handle and info buffer remain valid for the duration of the call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.nNumberOfLinks != 1
        || info.dwFileAttributes & 0x400 != 0
    {
        return Err(format!("unsafe link {}", path.display()).into());
    }
    let mut text = String::new();
    file.take(LIMIT + 1).read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT {
        return Err("oversized config or receipt".into());
    }
    Ok(Some(Document {
        sha256: digest(text.as_bytes())?,
        text,
    }))
}

fn stage(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut handle = OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = handle.write_all(bytes).and_then(|()| handle.sync_all());
    drop(handle);
    if let Err(e) = result {
        let _ = fs::remove_file(path);
        return Err(e.into());
    }
    Ok(())
}

fn verify_doc(doc: &Option<Document>) -> Result<()> {
    if let Some(d) = doc
        && (!is_hex64(&d.sha256) || digest(d.text.as_bytes())? != d.sha256)
    {
        return Err("invalid backup hash in receipt".into());
    }
    Ok(())
}

fn resolve_config_path(opts: &Options, client: &mut PluginClient) -> Result<PathBuf> {
    let raw = if let Some(ref explicit) = opts.config {
        if explicit.is_absolute() {
            explicit.clone()
        } else {
            std::env::current_dir()?.join(explicit)
        }
    } else {
        let loc: ConfigLocationReply = client
            .call_typed("config_location", EmptyParams {})
            .map_err(|(e, d)| {
                format!(
                    "plugin config_location failed ({e:?}): {}",
                    d.unwrap_or_default()
                )
            })?;
        if !safe_rel_path(&loc.rel_path) {
            return Err("plugin returned unsafe config relative path".into());
        }
        let base = if let Some(ref env_var) = loc.env_root
            && let Some(val) = std::env::var_os(env_var)
            && !val.is_empty()
        {
            PathBuf::from(val)
        } else {
            let home = std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(PathBuf::from)
                .ok_or("cannot resolve user home directory; pass --config PATH")?;
            match loc.fallback_home_rel {
                Some(ref sub) if safe_rel_path(sub) => home.join(sub),
                None => home,
                _ => return Err("plugin returned unsafe fallback_home_rel".into()),
            }
        };
        let mut resolved = base;
        for seg in loc.rel_path.split(['/', '\\']) {
            resolved.push(seg);
        }
        resolved
    };
    let parent = raw
        .parent()
        .ok_or("config path must have parent directory")?;
    let file_name = raw.file_name().ok_or("config path must have a file name")?;
    check_directory_chain(parent)?;
    // Canonicalize the deepest existing ancestor and strip any Windows `\\?\` verbatim prefix
    // so the receipt state key is identical before and after parent directories are created.
    let mut existing = parent;
    let mut missing = Vec::new();
    while !existing.exists() {
        if let Some(name) = existing.file_name() {
            missing.push(name.to_owned());
        }
        existing = existing
            .parent()
            .ok_or("config path has no existing ancestor")?;
    }
    let canon = existing.canonicalize()?;
    let canon_str = canon.to_string_lossy();
    let mut normalized = PathBuf::from(canon_str.strip_prefix(r"\\?\").unwrap_or(&canon_str));
    for seg in missing.into_iter().rev() {
        normalized.push(seg);
    }
    normalized.push(file_name);
    Ok(normalized)
}

fn state_dir_for(config_path: &Path) -> Result<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let home = exe.parent().ok_or("missing installation")?.to_owned();
    check_directory_chain(&home)?;
    let state_root = home.join("provider-state");
    let key = digest(
        config_path
            .to_str()
            .ok_or("invalid config path encoding")?
            .to_ascii_lowercase()
            .as_bytes(),
    )?;
    Ok((exe, state_root.join(key)))
}

fn load_receipt(state: &Path, plugin: &str, config: &Path) -> Result<Receipt> {
    let path = state.join("receipt.json");
    if check_directory_chain(state)?
        && let Some(doc) = read_regular(&path)?
    {
        let receipt: Receipt = serde_json::from_str(&doc.text)?;
        if receipt.plugin != plugin || receipt.config != config || receipt.transaction == 0 {
            return Err("stale provider ownership receipt".into());
        }
        verify_doc(&receipt.current)?;
        verify_doc(&receipt.previous)?;
        return Ok(receipt);
    }
    Ok(Receipt {
        plugin: plugin.to_owned(),
        config: config.to_owned(),
        transaction: 0,
        current: None,
        previous: None,
        reversible: false,
    })
}

fn write_config(target: &Path, before: Option<&Document>, after: Option<&Document>) -> Result<()> {
    if read_regular(target)?.as_ref() != before {
        return Err("target config changed during transaction".into());
    }
    let parent = target.parent().ok_or("missing config parent")?;
    if let Some(doc) = after {
        fs::create_dir_all(parent)?;
        check_directory_chain(parent)?;
        let temp = parent.join(".modelrelay-provider-stage");
        stage(&temp, doc.text.as_bytes())?;
        let replace = (|| -> Result<()> {
            if read_regular(&temp)?.as_ref() != Some(doc)
                || read_regular(target)?.as_ref() != before
            {
                return Err("staged content or destination changed".into());
            }
            fs::rename(&temp, target)?;
            Ok(())
        })();
        if replace.is_err() {
            let _ = fs::remove_file(temp);
        }
        replace
    } else {
        fs::remove_file(target)?;
        Ok(())
    }
}

pub fn run(action: Action) -> Result<()> {
    use Action::*;
    let opts = match &action {
        Plan(o) | Status(o) | Install(o) | Update(o) | Uninstall(o) | Rollback(o) => o,
    };
    let plugins_dir = default_plugins_dir(opts.plugins_dir.as_deref())
        .map_err(|e| format!("unable to locate plugins directory ({e:?})"))?;
    let required_caps: &[&str] = match opts.target {
        Target::Provider => &["provider"],
        Target::Mcp => &["mcp_config"],
        Target::All => &["provider", "mcp_config"],
    };
    let mut client = PluginClient::start(&plugins_dir, &opts.plugin, "provider", required_caps)
        .map_err(|e| format!("provider plugin '{}' blocked ({e:?})", opts.plugin))?;
    let config_path = resolve_config_path(opts, &mut client)?;
    let (exe_path, state) = state_dir_for(&config_path)?;
    if check_directory_chain(&state)? && read_regular(&state.join("pending.json"))?.is_some() {
        return Err(format!(
            "active or interrupted provider transaction. Preserve {} for recovery",
            state.display()
        )
        .into());
    }
    let old = load_receipt(&state, &opts.plugin, &config_path)?;
    let live = read_regular(&config_path)?;

    println!("Provider plugin  {}", opts.plugin);
    println!("Config target    {}", config_path.display());

    // Drift check whenever a receipt claims ownership.
    let owned = old.transaction > 0 && old.current.is_some();
    if owned && live != old.current {
        println!(
            "  Conflict/drift detected: recorded {} vs live {}",
            old.current.as_ref().map_or("missing", |d| &d.sha256),
            live.as_ref().map_or("missing", |d| &d.sha256)
        );
        return Err("ownership conflict or drift; no silent overwrite".into());
    }

    if matches!(action, Status(_)) {
        println!(
            "  State     {}",
            if owned { "managed" } else { "unmanaged" }
        );
        println!(
            "  Current   {}",
            live.as_ref().map_or("missing", |d| &d.sha256)
        );
        println!("  Tx        {}", old.transaction);
        return Ok(());
    }

    let installation = exe_path.parent().ok_or("missing installation")?;
    let load_routes = || {
        modelrelay_core::live::provider_routes(installation).map_err(|e| {
            format!("Cannot verify operator config/relay.json and installation pins ({e:?})")
        })
    };
    let mut source_digest = None;
    let (desired, managed_keys): (Option<Document>, Vec<String>) = match action {
        Rollback(_) => {
            if !old.reversible {
                return Err("no transaction to roll back".into());
            }
            (old.previous.clone(), vec!["rollback".into()])
        }
        Update(_) if !owned => return Err("missing owned installation; use install".into()),
        Uninstall(_) if !owned => {
            return Err("missing owned installation; nothing to uninstall".into());
        }
        Install(_) if owned => return Err("already owned; use update".into()),
        _ => {
            let mode = match action {
                Plan(_) => {
                    if owned {
                        ConfigMode::Update
                    } else {
                        ConfigMode::Install
                    }
                }
                Install(_) => ConfigMode::Install,
                Update(_) => ConfigMode::Update,
                Uninstall(_) => ConfigMode::Uninstall,
                _ => unreachable!(),
            };
            let routes = if mode != ConfigMode::Uninstall && opts.target != Target::Mcp {
                if !client
                    .manifest
                    .capabilities
                    .iter()
                    .any(|c| c == "provider_routes")
                {
                    return Err(
                        "provider plugin lacks provider_routes support; update the pinned plugin"
                            .into(),
                    );
                }
                let (digest, routes) = load_routes()?;
                source_digest = Some(digest);
                for route in &routes {
                    println!(
                        "  Route {}  context={} input={} output={}",
                        route.id,
                        route.context,
                        route
                            .input_limit
                            .map_or_else(|| "unset".to_owned(), |n| n.to_string()),
                        route.output_cap
                    );
                }
                Some(routes)
            } else {
                None
            };
            let exe_display = exe_path.to_string_lossy();
            let exe_clean = exe_display.strip_prefix(r"\\?\").unwrap_or(&exe_display);
            let reply: ApplyConfigReply = client
                .call_typed(
                    "apply_config",
                    ApplyConfigParams {
                        routes,
                        current_json: live.as_ref().map(|d| d.text.clone()),
                        mode,
                        target: opts.target.to_sdk(),
                        relay_url: Some(opts.relay_url.clone()),
                        modelrelay_exe: Some(exe_clean.to_owned()),
                        mcp_role: opts.mcp_role.clone(),
                    },
                )
                .map_err(|(e, d)| {
                    format!(
                        "provider plugin rejected {mode:?} ({e:?}): {}",
                        d.unwrap_or_else(|| "conflict or invalid input".into())
                    )
                })?;
            let doc = Document {
                sha256: digest(reply.desired_json.as_bytes())?,
                text: reply.desired_json,
            };
            (Some(doc), reply.managed_keys)
        }
    };

    println!("  Managed keys  {}", managed_keys.join(", "));
    println!(
        "  Current       {}",
        live.as_ref().map_or("missing", |d| &d.sha256)
    );
    println!(
        "  Proposed      {}",
        desired.as_ref().map_or("remove", |d| &d.sha256)
    );

    if matches!(action, Plan(_)) {
        return Ok(());
    }
    if desired == live {
        println!("No-op. No changes required.");
        return Ok(());
    }

    println!("Type APPLY to approve these provider configuration changes.");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    if answer
        .trim_end_matches(['\r', '\n'])
        .strip_prefix('\u{feff}')
        .unwrap_or(answer.trim_end_matches(['\r', '\n']))
        != "APPLY"
    {
        return Err("confirmation declined".into());
    }
    if let Some(expected) = source_digest
        && load_routes()?.0 != expected
    {
        return Err("operator preset changed during confirmation; plan again".into());
    }
    if read_regular(&config_path)? != live
        || load_receipt(&state, &opts.plugin, &config_path)? != old
    {
        return Err("config or receipt changed after confirmation".into());
    }

    let new = Receipt {
        plugin: opts.plugin.clone(),
        config: config_path.clone(),
        transaction: old
            .transaction
            .checked_add(1)
            .ok_or("transaction overflow")?,
        current: desired.clone(),
        previous: live.clone(),
        reversible: !matches!(action, Rollback(_)),
    };
    let pending = state.join("pending.json");
    let bytes = serde_json::to_vec(&new)?;
    if bytes.len() as u64 > LIMIT {
        return Err("receipt too large".into());
    }
    fs::create_dir_all(&state)?;
    check_directory_chain(&state)?;
    stage(&pending, &bytes)?;
    let apply_res = (|| -> Result<()> {
        write_config(&config_path, live.as_ref(), desired.as_ref())?;
        if read_regular(&config_path)? != desired {
            return Err("post-write verification failed".into());
        }
        fs::rename(&pending, state.join("receipt.json"))?;
        Ok(())
    })();
    if let Err(err) = apply_res {
        let _ = write_config(&config_path, desired.as_ref(), live.as_ref());
        let _ = fs::remove_file(&pending);
        return Err(err);
    }
    println!(
        "Applied transaction {}. Receipt saved in {}",
        new.transaction,
        state.display()
    );
    Ok(())
}

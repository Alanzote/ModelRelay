//! Project-local skill transactions for the portable Windows CLI (`v3.3`).
//! Generic roles are compiled into `modelrelay-skills`; both the skill directory layout
//! (`provider` plugin) and platform delegation binding (`skill_binding` plugin) are loaded from
//! explicitly pinned plugins so core contains zero OpenCode or T3 Code assumptions.
use modelrelay_core::plugin_host::{PluginClient, default_plugins_dir, sole_enabled_plugin};
use modelrelay_plugin_sdk::{
    EmptyParams, provider::SkillsLayoutReply as LayoutReply, skill_binding::SkillBindingPayload,
};
use modelrelay_skills::{ROLES, SkillBinding, VERSION};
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

#[derive(clap::Args)]
pub struct Project {
    /// Existing project root
    #[arg(default_value = ".")]
    project: PathBuf,
    /// Enabled skill binding plugin ID (recorded in receipt; e.g. t3-opencode)
    #[arg(long)]
    binding: Option<String>,
    /// Enabled provider plugin ID supplying skill target layout (defaults to sole enabled provider)
    #[arg(long)]
    provider: Option<String>,
    /// Override plugin directory (defaults to `<modelrelay-dir>/plugins`)
    #[arg(long)]
    plugins_dir: Option<PathBuf>,
}

#[derive(clap::Subcommand)]
pub enum Action {
    /// Preview installation or upgrade without writing
    Plan(Project),
    /// Compare installed skills to the receipt and available release
    Status(Project),
    /// Install into an empty set of role paths
    Install(Project),
    /// Upgrade an unchanged owned installation to the selected binding and release
    Update(Project),
    /// Remove unchanged owned skills
    Uninstall(Project),
    /// Undo the latest approved change
    Rollback(Project),
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
#[serde(deny_unknown_fields)]
struct Document {
    sha256: String,
    text: String,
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

fn safe_skills_dir(rel: &str) -> bool {
    !rel.is_empty()
        && rel.is_ascii()
        && !rel.starts_with(['/', '\\'])
        && rel.split('/').all(|seg| {
            !matches!(seg, "" | "." | "..")
                && !seg.contains(['\\', ':'])
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
}

// Inspect every existing directory, including ancestors of the supplied project.
fn directory(path: &Path) -> Result<bool> {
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

fn read(path: &Path) -> Result<Option<Document>> {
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
    // SAFETY: the file handle and writable information buffer live through the call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.nNumberOfLinks != 1
        || info.dwFileAttributes & 0x400 != 0
    {
        return Err(format!("unsafe link {}", path.display()).into());
    }
    let mut text = String::new();
    file.take(LIMIT + 1).read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT {
        return Err("oversized skill or receipt".into());
    }
    Ok(Some(Document {
        sha256: digest(text.as_bytes())?,
        text,
    }))
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
#[serde(deny_unknown_fields)]
struct Bundle {
    manifest: String,
    files: [Document; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    binding: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    skills_dir: Option<String>,
}

impl Bundle {
    fn verify(&self) -> Result<()> {
        if !is_hex64(&self.manifest) {
            return Err("invalid receipt manifest digest".into());
        }
        if let Some(ref rel) = self.skills_dir
            && !safe_skills_dir(rel)
        {
            return Err("invalid receipt skills_dir".into());
        }
        for doc in &self.files {
            if !is_hex64(&doc.sha256) || digest(doc.text.as_bytes())? != doc.sha256 {
                return Err("invalid backup hash".into());
            }
        }
        Ok(())
    }
}

fn load_provider_layout(plugins_dir: &Path, provider_id: &str) -> Result<String> {
    let mut client = PluginClient::start(plugins_dir, provider_id, "provider", &["skills_layout"])
        .map_err(|e| format!("provider plugin '{provider_id}' blocked ({e:?})"))?;
    let layout: LayoutReply =
        client
            .call_typed("skills_layout", EmptyParams {})
            .map_err(|(e, d)| {
                format!(
                    "provider plugin '{provider_id}' skills_layout failed ({e:?}): {}",
                    d.unwrap_or_default()
                )
            })?;
    if !safe_skills_dir(&layout.skills_dir) {
        return Err("provider plugin returned unsafe skills_dir".into());
    }
    Ok(layout.skills_dir)
}

fn load_binding_bundle(
    plugins_dir: &Path,
    binding_id: &str,
    provider_id: &str,
    skills_dir: &str,
) -> Result<Bundle> {
    let mut client =
        PluginClient::start(plugins_dir, binding_id, "skill_binding", &["skill_binding"])
            .map_err(|e| format!("skill binding plugin '{binding_id}' blocked ({e:?})"))?;
    let payload: SkillBindingPayload =
        client
            .call_typed("binding", EmptyParams {})
            .map_err(|(e, d)| {
                format!(
                    "skill binding plugin '{binding_id}' failed ({e:?}): {}",
                    d.unwrap_or_default()
                )
            })?;
    let binding = SkillBinding {
        id: payload.id,
        worker_md: payload.worker_md,
        dispatcher_md: payload.dispatcher_md,
    };
    if binding.id != binding_id {
        return Err("skill binding plugin returned mismatched binding id".into());
    }
    let rendered = modelrelay_skills::render_with_binding(&binding)?;
    let files = rendered.files.map(|f| Document {
        sha256: f.sha256,
        text: f.text,
    });
    Ok(Bundle {
        manifest: rendered.manifest_sha256,
        files,
        binding: Some(rendered.binding),
        provider: Some(provider_id.to_owned()),
        skills_dir: Some(skills_dir.to_owned()),
    })
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Receipt {
    project: PathBuf,
    project_id: [u32; 3],
    transaction: u64,
    current: Option<Bundle>,
    previous: Option<Bundle>,
    reversible: bool,
}

struct Paths {
    project: PathBuf,
    project_id: [u32; 3],
    _project_handle: File,
    skills: PathBuf,
    state: PathBuf,
}

impl Paths {
    fn open_project(arg: &Project) -> Result<(PathBuf, [u32; 3], File, PathBuf)> {
        let project = arg.project.as_path();
        let input = if project.is_absolute() {
            project.to_owned()
        } else {
            if project.has_root()
                || project
                    .components()
                    .any(|c| matches!(c, Component::Prefix(_)))
            {
                return Err("ambiguous project path".into());
            }
            std::env::current_dir()?.join(project)
        };
        if !directory(&input)? {
            return Err("missing project".into());
        }
        let project = input.canonicalize()?;
        if project.parent().is_none() || !directory(&project)? {
            return Err("unsafe project".into());
        }
        // Hold the project without delete sharing through preview and commit.
        let handle = File::options()
            .read(true)
            .share_mode(3)
            .custom_flags(0x02000000 | 0x00200000)
            .open(&project)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: both the directory handle and output buffer remain valid.
        if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut info) } == 0
            || info.dwFileAttributes & 0x400 != 0
        {
            return Err("unverified project identity".into());
        }
        let project_id = [
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
        ];
        let home = std::env::current_exe()?
            .parent()
            .ok_or("missing installation")?
            .to_owned();
        directory(&home)?;
        let home = home.canonicalize()?;
        let state = home.join("skill-state");
        if home.starts_with(&project) || project.starts_with(&state) {
            return Err(
                "keep the portable installation and skill state outside the project".into(),
            );
        }
        let key = digest(
            project
                .to_str()
                .ok_or("invalid project encoding")?
                .as_bytes(),
        )?;
        Ok((project, project_id, handle, state.join(key)))
    }

    fn receipt_at(project: &Path, project_id: [u32; 3], state: &Path) -> Result<Receipt> {
        let path = state.join("receipt.json");
        if directory(state)?
            && let Some(doc) = read(&path)?
        {
            let receipt: Receipt = serde_json::from_str(&doc.text)?;
            if receipt.project != project
                || receipt.project_id != project_id
                || receipt.transaction == 0
            {
                return Err("stale ownership receipt".into());
            }
            for bundle in receipt.current.iter().chain(&receipt.previous) {
                bundle.verify()?;
            }
            return Ok(receipt);
        }
        Ok(Receipt {
            project: project.to_owned(),
            project_id,
            transaction: 0,
            current: None,
            previous: None,
            reversible: false,
        })
    }

    fn with_skills_dir(
        project: PathBuf,
        project_id: [u32; 3],
        handle: File,
        state: PathBuf,
        skills_dir: &str,
    ) -> Self {
        Self {
            skills: project.join(skills_dir),
            project,
            project_id,
            _project_handle: handle,
            state,
        }
    }

    fn receipt(&self) -> Result<Receipt> {
        Self::receipt_at(&self.project, self.project_id, &self.state)
    }
}

fn installed(dir: &Path) -> Result<Option<Document>> {
    if !directory(dir)? {
        return Ok(None);
    }
    let mut entries = fs::read_dir(dir)?;
    if entries
        .next()
        .transpose()?
        .is_none_or(|f| f.file_name() != "SKILL.md")
        || entries.next().is_some()
    {
        return Err(format!("conflict in {}", dir.display()).into());
    }
    let path = dir.join("SKILL.md");
    if fs::symlink_metadata(&path)?.permissions().readonly() {
        return Err(format!("read-only skill {}", path.display()).into());
    }
    Ok(Some(read(&path)?.ok_or("missing skill")?))
}

fn file(bundle: &Option<Bundle>, index: usize) -> Option<&Document> {
    bundle.as_ref().map(|b| &b.files[index])
}

fn hash(doc: Option<&Document>) -> &str {
    doc.map_or("missing", |d| &d.sha256)
}

fn check_targets(
    paths: &Paths,
    receipt: &Receipt,
    source: Option<&Bundle>,
    desired: &Option<Bundle>,
    preview: bool,
) -> Result<()> {
    let mut conflict = false;
    for (i, role) in ROLES.iter().enumerate() {
        let dir = paths.skills.join(role);
        let current = installed(&dir)?;
        let base = file(&receipt.current, i);
        let next = file(desired, i);
        let status = if current.as_ref() != base {
            conflict = true;
            "conflict"
        } else if base.is_none() {
            "missing"
        } else if source.is_some_and(|src| {
            receipt
                .current
                .as_ref()
                .is_some_and(|b| b.manifest != src.manifest)
        }) {
            "stale"
        } else {
            "managed"
        };
        let change = match (base, next) {
            _ if status == "conflict" => "blocked",
            _ if base == next => "no-op",
            (None, _) => "create",
            (_, None) => "remove",
            _ => "replace",
        };
        if preview {
            println!("  {role}/SKILL.md  |  {status}  |  {change}");
            if current.as_ref() != base {
                println!("    Recorded  {}", hash(base));
            }
            if current.is_some() {
                println!("    Current   {}", hash(current.as_ref()));
            }
            if current.as_ref() != next && next.is_some() {
                println!("    Proposed  {}", hash(next));
            }
        }
    }
    if conflict {
        return Err("ownership conflict or drift; no adoption".into());
    }
    Ok(())
}

fn stage(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut handle = OpenOptions::new().write(true).create_new(true).open(path)?;
    let result = handle.write_all(bytes).and_then(|()| handle.sync_all());
    drop(handle);
    if let Err(e) = result {
        fs::remove_file(path)?;
        return Err(e.into());
    }
    Ok(())
}

// A successful step has a matching inverse. Keep staging on the target volume.
fn change(dir: &Path, before: Option<&Document>, after: Option<&Document>) -> Result<()> {
    if installed(dir)?.as_ref() != before {
        return Err("target changed during transaction".into());
    }
    let target = dir.join("SKILL.md");
    if let Some(doc) = after {
        if before.is_none() {
            fs::create_dir(dir)?;
        }
        let temp = dir.join(".modelrelay-stage");
        let result = (|| -> Result<()> {
            stage(&temp, doc.text.as_bytes())?;
            let replace = (|| -> Result<()> {
                if read(&temp)?.as_ref() != Some(doc) || read(&target)?.as_ref() != before {
                    return Err("staged content or destination changed".into());
                }
                fs::rename(&temp, &target)?;
                Ok(())
            })();
            if replace.is_err() {
                fs::remove_file(temp)?;
            }
            replace
        })();
        if result.is_err() && before.is_none() {
            fs::remove_dir(dir)?;
        }
        result
    } else {
        let old = before.ok_or("no owned file")?;
        fs::remove_file(&target)?;
        if let Err(e) = fs::remove_dir(dir) {
            stage(&target, old.text.as_bytes())?;
            return Err(e.into());
        }
        Ok(())
    }
}

fn apply(paths: &Paths, old: &Receipt, new: &Receipt, source: Option<&Bundle>) -> Result<()> {
    let pending = paths.state.join("pending.json");
    let bytes = serde_json::to_vec(new)?;
    if bytes.len() as u64 > LIMIT {
        return Err("receipt too large".into());
    }
    fs::create_dir_all(&paths.state)?;
    directory(&paths.state)?;
    // Exclusive creation serializes writers. On interruption the journal remains.
    stage(&pending, &bytes)?;
    let mut done = Vec::new();
    let result = (|| -> Result<()> {
        if paths.receipt()? != *old {
            return Err("receipt changed after preview".into());
        }
        check_targets(paths, old, source, &new.current, false)?;
        if new.current.is_some() {
            fs::create_dir_all(&paths.skills)?;
            directory(&paths.skills)?;
        }
        for (i, role) in ROLES.iter().enumerate() {
            let before = file(&old.current, i);
            let after = file(&new.current, i);
            if before != after {
                change(&paths.skills.join(role), before, after)?;
                done.push(i);
            }
        }
        check_targets(paths, new, source, &new.current, false)?;
        if paths.receipt()? != *old || read(&pending)?.is_none_or(|d| d.text.as_bytes() != bytes) {
            return Err("transaction state changed".into());
        }
        fs::rename(&pending, paths.state.join("receipt.json"))?;
        Ok(())
    })();
    if let Err(error) = result {
        for i in done.into_iter().rev() {
            change(
                &paths.skills.join(ROLES[i]),
                file(&new.current, i),
                file(&old.current, i),
            )?;
        }
        check_targets(paths, old, source, &old.current, false)?;
        fs::remove_file(pending)?;
        return Err(error);
    }
    Ok(())
}

fn installed_version(bundle: &Option<Bundle>) {
    match bundle {
        Some(b) => {
            let version = modelrelay_skills::parse_version(&b.files[0].text).unwrap_or("unknown");
            let binding = b
                .binding
                .as_deref()
                .or_else(|| modelrelay_skills::parse_binding(&b.files[0].text))
                .unwrap_or("legacy");
            println!("Installed {version} ({binding})  {}", b.manifest);
        }
        None => println!("No managed skills installed."),
    }
}

pub fn run(action: Action) -> Result<()> {
    use Action::*;
    let arg = match &action {
        Plan(p) | Status(p) | Install(p) | Update(p) | Uninstall(p) | Rollback(p) => p,
    };
    let (project, project_id, handle, state) = Paths::open_project(arg)?;
    if directory(&state)? && read(&state.join("pending.json"))?.is_some() {
        return Err(format!(
            "active or interrupted transaction. Preserve {} for recovery",
            state.display()
        )
        .into());
    }
    let old = Paths::receipt_at(&project, project_id, &state)?;

    let plugins_dir = default_plugins_dir(arg.plugins_dir.as_deref()).ok();
    let provider_id = match arg.provider.clone() {
        Some(p) => Some(p),
        None => old
            .current
            .as_ref()
            .and_then(|b| b.provider.clone())
            .or_else(|| old.previous.as_ref().and_then(|b| b.provider.clone()))
            .or_else(|| {
                plugins_dir
                    .as_deref()
                    .and_then(|dir| sole_enabled_plugin(dir, "provider").ok())
            }),
    };

    let skills_dir = if let Some(ref rel) = old
        .current
        .as_ref()
        .and_then(|b| b.skills_dir.clone())
        .or_else(|| old.previous.as_ref().and_then(|b| b.skills_dir.clone()))
    {
        // If explicit --provider was supplied and differs from receipt, query it to verify layout.
        if let Some(ref pid) = arg.provider {
            let pdir = plugins_dir
                .as_deref()
                .ok_or("missing plugins directory for provider layout lookup")?;
            let queried = load_provider_layout(pdir, pid)?;
            if queried != *rel && old.current.is_some() {
                return Err("provider skills_dir conflicts with existing receipt".into());
            }
            queried
        } else {
            rel.clone()
        }
    } else {
        let pdir = plugins_dir.as_deref().ok_or(
            "missing plugins directory; pass --plugins-dir or place pinned plugins under plugins/",
        )?;
        let pid = provider_id
            .as_deref()
            .ok_or("ambiguous or missing provider plugin; pass --provider <ID>")?;
        load_provider_layout(pdir, pid)?
    };

    let binding_id = match arg.binding.clone() {
        Some(b) => Some(b),
        None => old
            .current
            .as_ref()
            .and_then(|b| b.binding.clone())
            .or_else(|| {
                plugins_dir
                    .as_deref()
                    .and_then(|dir| sole_enabled_plugin(dir, "skill_binding").ok())
            }),
    };

    let needs_source = matches!(action, Plan(_) | Install(_) | Update(_))
        || (matches!(action, Status(_)) && binding_id.is_some() && plugins_dir.is_some());

    let source = if needs_source {
        let pdir = plugins_dir.as_deref().ok_or(
            "missing plugins directory; pass --plugins-dir or place pinned plugins under plugins/",
        )?;
        let bid = binding_id
            .as_deref()
            .ok_or("missing skill binding; pass --binding <NAME>")?;
        let pid = provider_id
            .as_deref()
            .ok_or("missing provider plugin; pass --provider <ID>")?;
        Some(load_binding_bundle(pdir, bid, pid, &skills_dir)?)
    } else {
        None
    };

    let paths = Paths::with_skills_dir(project, project_id, handle, state, &skills_dir);
    println!("Skills directory  {}", paths.skills.display());
    if let Some(ref src) = source {
        println!(
            "Available release {VERSION} ({})  {}",
            src.binding.as_deref().unwrap_or("unknown"),
            src.manifest
        );
    }

    let desired = match action {
        Uninstall(_) => None,
        Rollback(_) if old.reversible => old.previous.clone(),
        Rollback(_) => return Err("no transaction to roll back".into()),
        Status(_) => old.current.clone(),
        _ => source.clone(),
    };

    check_targets(&paths, &old, source.as_ref(), &desired, true)?;
    installed_version(&old.current);
    match action {
        Plan(_) | Status(_) => {
            match (&old.current, &source) {
                (Some(bundle), Some(src)) if bundle.manifest == src.manifest => {
                    println!("All three skills match the current release.")
                }
                (Some(_), Some(_)) => {
                    println!(
                        "Use modelrelay skills update --binding <NAME> to upgrade this project."
                    )
                }
                (Some(_), None) => println!("Managed skills match the recorded receipt."),
                (None, _) => {
                    println!("Use modelrelay skills install --binding <NAME> to add these skills.")
                }
            }
            return Ok(());
        }
        Update(_) if old.current.is_none() => {
            return Err("missing installation; use install".into());
        }
        Install(_) if old.current.is_some() && old.current != desired => {
            return Err("stale installation; use update".into());
        }
        _ => (),
    }
    if desired == old.current {
        println!("No-op. No changes required.");
        return Ok(());
    }
    let new = Receipt {
        project: paths.project.clone(),
        project_id: paths.project_id,
        transaction: old
            .transaction
            .checked_add(1)
            .ok_or("transaction overflow")?,
        current: desired,
        previous: old.current.clone(),
        reversible: !matches!(action, Rollback(_)),
    };
    println!(
        "Type APPLY to approve these changes and confirm exclusive access to an idle project with no active batch."
    );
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
    if Paths::open_project(arg)?.0 != paths.project || paths.receipt()? != old {
        return Err("project or receipt changed after confirmation".into());
    }
    check_targets(&paths, &old, source.as_ref(), &new.current, false)?;
    apply(&paths, &old, &new, source.as_ref())?;
    println!(
        "Applied transaction {}. Receipt saved in {}",
        new.transaction,
        paths.state.display()
    );
    installed_version(&new.current);
    if new.current.is_some() {
        println!(
            "Before new work, reload the installed Architect skill in an idle project. Start a fresh conversation if the catalog is stale."
        );
    }
    Ok(())
}

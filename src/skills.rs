//! Project-local skill transactions for the portable Windows CLI.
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

const V32: &str = "aeb4d1e11ec8706e8c7ed2a96c147cb3c16e80aa1b8b6a6f2b6ffc31913ea7ff";
const V32_OUTPUTS: [&str; 3] = [
    "125e022fd07eb83eace26d3d9045e17dbe6b98e90b881564794792cc4e1f2b33",
    "938ad7a8459516ed7d2e10a837a31ea4ab3be8f88b6debaa94e17b479bd9f788",
    "b0e33694a2d723a6a554fd1ec66f0dff8a55aa9e8ca58bc7000441fbd9f6519e",
];
const V31: &str = "fa6b262849de7b8e42c20e8eccaa244b56788ecb4601e860757def2abb58f598";
const V31_OUTPUTS: [&str; 3] = [
    "d973b4c3bd9ca4fa323ef9b2303ef36250c5938d3529557e861200a1f7b4b3f8",
    "8622fe70ac1c2fa1ef6102595f20500a4b6ea783390a6253eed1f8f300028d35",
    "3240a8e1d6d718a8fb095456709aaab456acce2710d49051cbba6df0e0f79d99",
];
const ALPHA: &str = "30ff67f4d67097fd05235d7ad01925a0b28eae4d81aec2edd3d1ea004571527e";
const ALPHA_OUTPUTS: [&str; 3] = [
    "694bbc77ec4153482738a00353bf36355d83de6660b3e0e0f3dcb5808597eb8f",
    "ab8e56ec731ce621c19a0a1b172408f9413783aa9ad1df9f93b87c235a66f9c5",
    "10e046f8d886a2bafd452d5598afeb1def8671c1c099478c2745fc8bdd09514b",
];
const ALPHA5: &str = "4ff85b10ff4d258f54a5fbb35589e853895e81caf56ce4807a76529085b7d323";
const ALPHA5_OUTPUTS: [&str; 3] = [
    "241baf0a1e90dcaacd71a1af8b7776d711988d05b80b0f468d109588320aed73",
    "a2666d109bfd4d7a07619127f61fb30843bac487d56434aedcf6da7683d1ba9a",
    "daf85610ba5a8dd6bde64085915dba1c0b9696fc2f293b5e761eed1702d9fceb",
];
const ALPHA4: &str = "1dc16f94564d203a81af9057f71e835844f8cba3ec968a2d54d802e01a2e5c84";
const ALPHA4_OUTPUTS: [&str; 3] = [
    "0d4007e36b3e41f2227fdf2a8f2b1c669014aaa378b0636b15c67f431391d56e",
    "4edaf47748d06923d8cc8c2678cd35e32c43fa298c1bfe28db8f4e99ca681afa",
    "9b4f37413f3bfb5f18882f4babbba08863f2ee1a1c814d04dc6cceca913fe29b",
];
const ALPHA3: &str = "1b80f0afe7d2652f11f54252e9c9fc8c3b28b121b16f36253b442166a731aacd";
const ALPHA3_OUTPUTS: [&str; 3] = [
    "e8d9296cea7543c00da721cfbfe6941ec3b76ccfa0d5a1a55e4c74b656fa98cb",
    "5e64f948a4e2e716fb0ff2b54e6623b9446c91895481282801c68d55dd4bbb07",
    "310f58a763a5d2c5341d3246772177b7572b226fec3b389ded4c326fc8864011",
];
const ALPHA2: &str = "ba435f401577513d51af0650ac064a9596af877f8cbd3ba977b1038e8ec5a1a7";
const ALPHA2_OUTPUTS: [&str; 3] = [
    "5d87ea4df9de8e05ec3249d3cf2d0ac9a28151898c2a1e6520f1b5dc157e733d",
    "c6ae51c6adbce933678b68936471cae22b16aa61c466e3e35c7a282b59cc2eb2",
    "843b52509cf51de94a83c3c49428f4102379223639b7661540ffc39c621dc955",
];
const ALPHA1: &str = "20a498f7a47466e9c1283c0c062704314795652704c7e063202f1a785cdb08c9";
const ALPHA1_OUTPUTS: [&str; 3] = [
    "142af1a85f5988b29bc9b15963e2d5aa47eedbe464bc873ac310b7e8789bb011",
    "4349146289a4ff98a343fdc00b442709f4b92d1700f778733001c71efc1ba846",
    "b6020a34a1ff86c4d61f9bee01b3c022684a3e2cc9dde6d707b417beb35443b3",
];
const V27_OUTPUTS: [&str; 3] = [
    "41bcdd76dd93c5290dd4d2250950c536e218ab7b1ce1147a1ab118114324a53f",
    "3bc32411a22592e47fa8642968e1857b57502ea73007199a131f658f22e9c727",
    "504629cbd03c3731c1af1a1f04c2d78f4de33a139636ded9eda277fa31b5dd74",
];
fn release_pin(path: &Path) -> &'static str {
    if path.ends_with("skills-v3.2") {
        V32
    } else if path.ends_with("skills-v3.1") {
        V31
    } else if path.ends_with("skills-v3-alpha6") {
        ALPHA
    } else {
        PIN
    }
}
const PIN: &str = "9bcaa9713446e39962a578344a0a33b67355284be3b7e7776744fc9bfc7c8dc9";
const V2_6_OUTPUTS: [&str; 3] = [
    "87b05b535c94604a3f6f54b2925c22f2c013f670a819a4a4c0f7fc5a21da2797",
    "a1831355faffd15786924aad0faf6dafa9046096b8f69ee8171cc67fbafbd2f2",
    "7538ed4cae7f7eb5ec0008b5e63cd1fad638a09340a22f2787022d30bf2756d2",
];
const V2_6_PIN: &str = "76d3efe225bdbb9be5ba0d824b458cb32fce715cbf76d0a2d8ddbfd3b486d368";
const V2_5_OUTPUTS: [&str; 3] = [
    "534f6ab8e80b9451262183568b8da02b4f1ce03ae9e3cccd1e425e24ebcd1014",
    "1f8fd5f40ec69d0e89a8632f293b446413ecd320d214ddb0052aeee588d05ef8",
    "aa3ad1b035b0ce36390b29b377ecdb24605db13458a4cb891ff98b09179102f9",
];
const V2_5_PIN: &str = "adc539a38bd45a2fba3ad68ab8b72c2e24505432aabe0dcbca46eb84310cf3de";
const V2_4_OUTPUTS: [&str; 3] = [
    "d9f1225f830a6f81f2bc467a980cb11549c511a2bf1901a6384881da7be9ddca",
    "361561707a98cc1acada6f507d243d4de9cb18d3e42ac8e535cc6f3d4eda502f",
    "36f674e9b304c52c6044740c7c1f18e43a9db474f8e9f1adbf2b42c940590b29",
];
const V2_4_PIN: &str = "62ef46abf332c0466e0bbcdf742cb4481e15ff40e609cf5f71651625370ac952";
const V2_3_OUTPUTS: [&str; 3] = [
    "222f166021b24a99891dffd2ac97fdf1ab47912ba3344e02f6a6303bd928b06c",
    "4f3b5730de2b59c74737b8901a51009b1446aae8d092be5f44b921e9388cfaef",
    "e78ae4de854920c332951fb7d6439feaea0f35b5f2a2236119becbdf1a0f5a7f",
];
const V2_3_PIN: &str = "3a3281fc587c41062bb1b4631b9709eff044b3b1185558a4d0281e3e94f29015";
const V2_2_OUTPUTS: [&str; 3] = [
    "c8a7df37d5e66f71f72acfd82bc1047594a14578666f20f45f65a479b0526f10",
    "64f55fb896e7a76c456a41085e647e852665acf0a57e6b2956638f5a12ff4349",
    "f25d27429f0ae863dd333aef21f35c738925f1daac58072bcf069715831ad504",
];
const V2_2_PIN: &str = "115ae400aed18d79a7d75d563a2b1f1570d1e6351307d7c2357c6b2d8b77c2df";
const V2_1_OUTPUTS: [&str; 3] = [
    "325b02f4d5c0233ac3729f49603fb3a764f5c2e3be8a9d906e318f8aac06d8aa",
    "c313c01e106da4e9f2607a11f2a76ec9941eb00d477145ff75eefafa4b53f3ff",
    "dd93ba627d060da4a937d73f992d3dbf0c2a0112927995b956cd1bf0d9c9663b",
];
const V2_1_PIN: &str = "39aa80710691904feed7709ccf4a6c31832ed8166cd8825a10e472e31206c3b4";
const V2_OUTPUTS: [&str; 3] = [
    "538b5e43b5971dd6841860833af52c05c8e26af669a736b0d279fd07c56ba81b",
    "94b69d43e53b2f92f4bd15d887d432b19d8b4e8da502858abfee92dc86094e53",
    "ccf606eafbb1b36a55f23ce5abf4507e3c12e096c9f54765bfe4c0d0e2203268",
];
const V2_PIN: &str = "62a3c54a4c392c82f9e9667587e6d6ec3d86aacef6a54e6c16562dc942e7b61b";
const V1_OUTPUTS: [&str; 3] = [
    "cde71bdf10721362fc341f354de78e6957ab3d9fbbfe24df444f5c973a8d16d9",
    "e3d92d1b2b9a6063c4b75f40a78dc4f17feed789d6ca34231e1b2ac0d8528d18",
    "b4405ab75a968ec716ddd83c607a4b70a415df1c51d1d08550b0cf4b3bdbee2d",
];
const V1_PIN: &str = "bf4f9c47990e01670d3437ed7770fe3d68d995edbb0d44aec4c45f0977642194";
const ROLES: [&str; 3] = [
    "modelrelay-architect",
    "modelrelay-coordinator",
    "modelrelay-developer",
];
const LIMIT: u64 = 2_000_000;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(clap::Args)]
pub struct Project {
    /// Explicitly select the experimental v3 package
    #[arg(long)]
    alpha: bool,
    /// Select the capacity-aware v3.1 preview between closed batches
    #[arg(long = "v3-1", alias = "v3.1", conflicts_with = "alpha")]
    v31: bool,
    /// Select the hardened v3.2 preview between closed batches
    #[arg(long = "v3-2", alias = "v3.2", conflicts_with_all = ["alpha", "v31"])]
    v32: bool,
    /// Existing project root. Installation creates .opencode/skills as needed
    #[arg(default_value = ".")]
    project: PathBuf,
}

#[derive(clap::Subcommand)]
pub enum Action {
    /// Preview installation or upgrade without writing
    Plan(Project),
    /// Compare installed skills to the receipt and package
    Status(Project),
    /// Install into an empty set of role paths
    Install(Project),
    /// Upgrade an unchanged owned installation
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
    modelrelay::sha256(bytes).map_err(|_| "SHA-256 failed".into())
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
}

impl Bundle {
    fn verify(&self, source: &Bundle) -> Result<()> {
        if self == source {
            return Ok(());
        }
        let expected = match self.manifest.as_str() {
            V32 => V32_OUTPUTS,
            V31 => V31_OUTPUTS,
            ALPHA => ALPHA_OUTPUTS,
            ALPHA5 => ALPHA5_OUTPUTS,
            ALPHA4 => ALPHA4_OUTPUTS,
            ALPHA3 => ALPHA3_OUTPUTS,
            ALPHA2 => ALPHA2_OUTPUTS,
            ALPHA1 => ALPHA1_OUTPUTS,
            PIN => V27_OUTPUTS,
            V1_PIN => V1_OUTPUTS,
            V2_PIN => V2_OUTPUTS,
            V2_1_PIN => V2_1_OUTPUTS,
            V2_2_PIN => V2_2_OUTPUTS,
            V2_3_PIN => V2_3_OUTPUTS,
            V2_4_PIN => V2_4_OUTPUTS,
            V2_5_PIN => V2_5_OUTPUTS,
            V2_6_PIN => V2_6_OUTPUTS,
            _ => return Err("receipt conflicts with known releases".into()),
        };
        if self.files.each_ref().map(|doc| doc.sha256.as_str()) != expected {
            return Err("receipt conflicts with known releases".into());
        }
        for doc in &self.files {
            if digest(doc.text.as_bytes())? != doc.sha256 {
                return Err("invalid backup hash".into());
            }
        }
        Ok(())
    }
}

fn package(root: &Path) -> Result<Bundle> {
    if !directory(root)? {
        return Err("missing adjacent skills package".into());
    }
    let path = root.join("manifest.json");
    let manifest = read(&path)?.ok_or("missing manifest")?;
    let pin = release_pin(root);
    if manifest.sha256 != pin || modelrelay::executable_hash(&path).ok().as_deref() != Some(pin) {
        return Err("unreviewed skills manifest".into());
    }
    let data: serde_json::Value = serde_json::from_str(&manifest.text)?;
    let mut files = Vec::new();
    for role in ROLES {
        let dir = root.join(role);
        if !directory(&dir)? {
            return Err("missing package directory".into());
        }
        let doc = read(&dir.join("SKILL.md"))?.ok_or("missing packaged skill")?;
        if data["outputs"][format!("{role}/SKILL.md")] != doc.sha256 {
            return Err(format!("package hash mismatch for {role}").into());
        }
        files.push(doc);
    }
    Ok(Bundle {
        manifest: manifest.sha256,
        files: files.try_into().map_err(|_| "invalid bundle")?,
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
    package: PathBuf,
}

impl Paths {
    fn new(arg: &Project) -> Result<Self> {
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
        let package = home.join(if arg.v32 {
            "skills-v3.2"
        } else if arg.v31 {
            "skills-v3.1"
        } else if arg.alpha {
            "skills-v3-alpha6"
        } else {
            "skills-v2.7"
        });
        if home.starts_with(&project)
            || project.starts_with(&state)
            || project.starts_with(home.join("skills-v2.7"))
            || project.starts_with(home.join("skills-v3.2"))
            || project.starts_with(home.join("skills-v3.1"))
            || project.starts_with(home.join("skills-v3-alpha6"))
            || project.starts_with(home.join("skills-v3-alpha5"))
            || project.starts_with(home.join("skills-v3-alpha4"))
            || project.starts_with(home.join("skills-v3-alpha3"))
            || project.starts_with(home.join("skills-v3-alpha2"))
            || project.starts_with(home.join("skills-v2.2"))
            || project.starts_with(home.join("skills-v2.1"))
            || project.starts_with(home.join("skills-v2"))
            || project.starts_with(home.join("skills-v1"))
        {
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
        Ok(Self {
            project_id,
            _project_handle: handle,
            skills: project.join(".opencode/skills"),
            project,
            state: state.join(key),
            package,
        })
    }

    fn receipt(&self, source: &Bundle) -> Result<Receipt> {
        let path = self.state.join("receipt.json");
        if directory(&self.state)?
            && let Some(doc) = read(&path)?
        {
            let receipt: Receipt = serde_json::from_str(&doc.text)?;
            if receipt.project != self.project
                || receipt.project_id != self.project_id
                || receipt.transaction == 0
            {
                return Err("stale ownership receipt".into());
            }
            for bundle in receipt.current.iter().chain(&receipt.previous) {
                bundle.verify(source)?;
            }
            return Ok(receipt);
        }
        Ok(Receipt {
            project: self.project.clone(),
            project_id: self.project_id,
            transaction: 0,
            current: None,
            previous: None,
            reversible: false,
        })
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
        } else if receipt
            .current
            .as_ref()
            .is_some_and(|b| b.manifest != release_pin(&paths.package))
        {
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

fn apply(paths: &Paths, old: &Receipt, new: &Receipt, source: &Bundle) -> Result<()> {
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
        if paths.receipt(source)? != *old || package(&paths.package)? != *source {
            return Err("receipt or package changed after preview".into());
        }
        check_targets(paths, old, &new.current, false)?;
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
        check_targets(paths, new, &new.current, false)?;
        if paths.receipt(source)? != *old
            || read(&pending)?.is_none_or(|d| d.text.as_bytes() != bytes)
        {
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
        check_targets(paths, old, &old.current, false)?;
        fs::remove_file(pending)?;
        return Err(error);
    }
    Ok(())
}

fn installed_version(bundle: &Option<Bundle>) {
    match bundle {
        Some(b) if b.manifest == V1_PIN => println!("Installed v1  {V1_PIN}"),
        Some(b) if b.manifest == V2_PIN => println!("Installed v2  {V2_PIN}"),
        Some(b) if b.manifest == V2_1_PIN => println!("Installed v2.1  {V2_1_PIN}"),
        Some(b) if b.manifest == V2_2_PIN => println!("Installed v2.2  {V2_2_PIN}"),
        Some(b) if b.manifest == V2_3_PIN => println!("Installed v2.3  {V2_3_PIN}"),
        Some(b) if b.manifest == V2_4_PIN => println!("Installed v2.4  {V2_4_PIN}"),
        Some(b) if b.manifest == V2_5_PIN => println!("Installed v2.5  {V2_5_PIN}"),
        Some(b) if b.manifest == V2_6_PIN => println!("Installed v2.6  {V2_6_PIN}"),
        Some(b) if b.manifest == V32 => println!("Installed v3.2  {V32}"),
        Some(b) if b.manifest == V31 => println!("Installed v3.1  {V31}"),
        Some(b) if b.manifest == ALPHA => println!("Installed v3-alpha6  {ALPHA}"),
        Some(b) if b.manifest == ALPHA5 => println!("Installed v3-alpha5  {ALPHA5}"),
        Some(b) if b.manifest == ALPHA4 => println!("Installed v3-alpha4  {ALPHA4}"),
        Some(b) if b.manifest == ALPHA3 => println!("Installed v3-alpha3  {ALPHA3}"),
        Some(b) if b.manifest == ALPHA2 => println!("Installed v3-alpha2  {ALPHA2}"),
        Some(b) if b.manifest == ALPHA1 => println!("Installed v3-alpha  {ALPHA1}"),
        Some(_) => println!("Installed v2.7  {PIN}"),
        None => println!("No managed skills installed."),
    }
}

pub fn run(action: Action) -> Result<()> {
    use Action::*;
    let arg = match &action {
        Plan(p) | Status(p) | Install(p) | Update(p) | Uninstall(p) | Rollback(p) => p,
    };
    let paths = Paths::new(arg)?;
    println!("Skills directory  {}", paths.skills.display());
    let source = package(&paths.package)?;
    if arg.v32 {
        println!("Available release v3.2  {V32}");
    } else if arg.v31 {
        println!("Available release v3.1  {V31}");
    } else if arg.alpha {
        println!("Available release v3-alpha6  {ALPHA}");
    } else {
        println!("Available release v2.7  {PIN}");
    }
    if directory(&paths.state)? && read(&paths.state.join("pending.json"))?.is_some() {
        return Err(format!(
            "active or interrupted transaction. Preserve {} for recovery",
            paths.state.display()
        )
        .into());
    }
    let old = paths.receipt(&source)?;
    if matches!(action, Update(_))
        && old.current.as_ref().is_some_and(|b| {
            let alpha = matches!(
                b.manifest.as_str(),
                ALPHA | ALPHA5 | ALPHA4 | ALPHA3 | ALPHA2 | ALPHA1
            );
            if arg.v32 {
                !alpha && b.manifest != PIN && b.manifest != V31 && b.manifest != V32
            } else if arg.v31 {
                !alpha && b.manifest != PIN && b.manifest != V31
            } else if arg.alpha {
                !alpha && b.manifest != PIN
            } else {
                alpha || b.manifest == V31 || b.manifest == V32
            }
        })
    {
        return Err(
            "Upgrade from v2.7, Alpha or v3.1 with the explicit package flag, or use rollback"
                .into(),
        );
    }
    let desired = match action {
        Uninstall(_) => None,
        Rollback(_) if old.reversible => old.previous.clone(),
        Rollback(_) => return Err("no transaction to roll back".into()),
        _ => Some(source.clone()),
    };
    check_targets(&paths, &old, &desired, true)?;
    installed_version(&old.current);
    match action {
        Plan(_) | Status(_) => {
            match old.current {
                Some(bundle) if bundle == source => {
                    println!("All three skills match the current release.")
                }
                Some(_) => println!("Use modelrelay skills update to upgrade this project."),
                None => println!("Use modelrelay skills install to add these skills."),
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
    if answer.trim_end_matches(['\r', '\n']) != "APPLY" {
        return Err("confirmation declined".into());
    }
    if Paths::new(arg)?.project != paths.project
        || paths.receipt(&source)? != old
        || package(&paths.package)? != source
    {
        return Err("project, receipt or package changed after confirmation".into());
    }
    check_targets(&paths, &old, &new.current, false)?;
    apply(&paths, &old, &new, &source)?;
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

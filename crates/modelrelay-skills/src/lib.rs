//! Platform-agnostic embedded role skill renderer and SHA-256 digests.
//! Generic role definitions live in `templates/`; platform bindings are supplied at runtime by
//! `skill_binding` / `platform` plugins so zero agentic/skill platform schemas are hardcoded in core.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResearchRoutes {
    pub coordinator: String,
    pub architect: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleRoutes {
    pub architect: String,
    pub coordinator: String,
    pub developer: String,
    pub research: ResearchRoutes,
}

#[derive(Serialize)]
struct SkillManifest<'a> {
    binding: &'a str,
    outputs: BTreeMap<String, String>,
    routes: &'a RoleRoutes,
    schema: u32,
    version: &'static str,
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const BENCHMARK_SKILL_NAME: &str = "modelrelay-benchmark";

pub fn render_benchmark() -> SkillFile {
    let text =
        lf(include_str!("../skills/modelrelay-benchmark/SKILL.md")).replace("{{version}}", VERSION);
    SkillFile {
        name: BENCHMARK_SKILL_NAME,
        sha256: sha256_hex(text.as_bytes()),
        text,
    }
}

pub const ROLES: [&str; 3] = [
    "modelrelay-architect",
    "modelrelay-coordinator",
    "modelrelay-developer",
];

const ARCHITECT_MD: &str = include_str!("../templates/architect.md");
const COORDINATOR_MD: &str = include_str!("../templates/coordinator.md");
const DEVELOPER_MD: &str = include_str!("../templates/developer.md");
const DISPATCH_MD: &str = include_str!("../templates/dispatch.md");
const ROUTES_JSON: &str = include_str!("../templates/routes.json");
const SHARED_MD: &str = include_str!("../templates/shared.md");

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillBinding {
    pub id: String,
    pub worker_md: String,
    pub dispatcher_md: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillFile {
    pub name: &'static str,
    pub text: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderedBundle {
    pub version: &'static str,
    pub binding: String,
    pub manifest_sha256: String,
    pub manifest_json: String,
    pub files: [SkillFile; 3],
}

fn lf(raw: &str) -> String {
    raw.replace("\r\n", "\n")
}

pub fn valid_binding_id(id: &str) -> bool {
    (1..=80).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Validate a relative forward-slash skills directory path (e.g. `.opencode/skills`).
/// Rejects absolute paths, drive letters, backslashes, traversal, leading `-`, or shell characters.
pub fn safe_skills_dir(rel: &str) -> bool {
    !rel.is_empty()
        && rel.len() <= 240
        && rel.is_ascii()
        && !rel.starts_with(['/', '\\', '-'])
        && rel.split('/').all(|seg| {
            !matches!(seg, "" | "." | "..")
                && !seg.contains(['\\', ':'])
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        })
}

/// Pure-Rust FIPS 180-4 SHA-256 hex digest (no external crate or OS dependency).
pub fn sha256_hex(data: &[u8]) -> String {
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
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9).div_ceil(64) * 64);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for block in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*chunk);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write;
        let _ = write!(out, "{word:08x}");
    }
    out
}

pub fn render_with_binding(binding: &SkillBinding) -> Result<RenderedBundle, &'static str> {
    render_inner(binding, None)
}

/// Render all three role skills using `binding`, substituting `{{skills_dir}}` with the
/// validated relative `skills_dir` before computing SHA-256 digests.
pub fn render_with_binding_in(
    binding: &SkillBinding,
    skills_dir: &str,
) -> Result<RenderedBundle, &'static str> {
    if !safe_skills_dir(skills_dir) {
        return Err("invalid skills_dir");
    }
    render_inner(binding, Some(skills_dir))
}

fn render_inner(
    binding: &SkillBinding,
    skills_dir: Option<&str>,
) -> Result<RenderedBundle, &'static str> {
    if !valid_binding_id(&binding.id)
        || binding.worker_md.trim().is_empty()
        || binding.dispatcher_md.trim().is_empty()
    {
        return Err("invalid skill binding payload");
    }
    let routes: RoleRoutes =
        serde_json::from_str(&lf(ROUTES_JSON)).expect("valid templates/routes.json");
    assert_eq!(routes.coordinator, routes.developer);
    assert_ne!(routes.architect, routes.developer);
    assert_eq!(routes.research.architect, routes.architect);
    assert_eq!(routes.research.coordinator, routes.architect);

    let shared = lf(SHARED_MD).replace("{{version}}", VERSION);
    let mut worker_binding = lf(&binding.worker_md).replace("{{version}}", VERSION);
    let mut dispatcher_binding = lf(&binding.dispatcher_md).replace("{{version}}", VERSION);
    if let Some(dir) = skills_dir {
        worker_binding = worker_binding.replace("{{skills_dir}}", dir);
        dispatcher_binding = dispatcher_binding.replace("{{skills_dir}}", dir);
    }
    let dispatch_md = lf(DISPATCH_MD).replace("{{version}}", VERSION);
    let route_table = format!(
        "## Route table\n\nImplementation\n\n\
         - Architect: {}\n\
         - Coordinator: {}\n\
         - Developer: {}\n\
         \nResearch only (no Developer)\n\n\
         - Research Architect: {}\n\
         - Research Coordinator: {}\n",
        routes.architect,
        routes.coordinator,
        routes.developer,
        routes.research.architect,
        routes.research.coordinator,
    );

    let specs = [
        (
            "developer",
            "Developer",
            "modelrelay-developer",
            "Implement one assigned task and report changes and check results.",
            lf(DEVELOPER_MD).replace("{{version}}", VERSION),
        ),
        (
            "coordinator",
            "Coordinator",
            "modelrelay-coordinator",
            "Dispatch ready tasks and verify all worker results before completion.",
            lf(COORDINATOR_MD).replace("{{version}}", VERSION),
        ),
        (
            "architect",
            "Architect",
            "modelrelay-architect",
            "Plan and verify batches or perform delegated read-only research.",
            lf(ARCHITECT_MD).replace("{{version}}", VERSION),
        ),
    ];

    let mut rendered: BTreeMap<&'static str, SkillFile> = BTreeMap::new();
    for (role, title, name, description, role_md) in specs {
        let mut sections = vec![
            format!("---\nname: {name}\ndescription: {description}\n---\n"),
            format!(
                "ModelRelay {VERSION} | Active role: {title} | Binding: {}\n",
                binding.id
            ),
            shared.clone(),
            worker_binding.clone(),
            route_table.clone(),
            role_md,
        ];
        if role != "developer" {
            sections.push(dispatcher_binding.clone());
            sections.push(dispatch_md.clone());
        }
        if role == "architect" {
            let mut hashes = String::from("## Child release hashes (SHA-256)\n\n");
            for (child_name, file) in &rendered {
                hashes.push_str(&format!("{child_name}/SKILL.md {}\n", file.sha256));
            }
            sections.push(hashes);
        }
        let text = sections.join("\n");
        let sha256 = sha256_hex(text.as_bytes());
        rendered.insert(name, SkillFile { name, text, sha256 });
    }

    let files = [
        rendered.remove(ROLES[0]).unwrap(),
        rendered.remove(ROLES[1]).unwrap(),
        rendered.remove(ROLES[2]).unwrap(),
    ];
    let mut outputs = BTreeMap::new();
    for file in &files {
        outputs.insert(format!("{}/SKILL.md", file.name), file.sha256.clone());
    }
    let manifest = SkillManifest {
        binding: &binding.id,
        outputs,
        routes: &routes,
        schema: 1,
        version: VERSION,
    };
    let manifest_json = format!(
        "{}\n",
        serde_json::to_string_pretty(&manifest).expect("serialize manifest")
    );
    let manifest_sha256 = sha256_hex(manifest_json.as_bytes());
    Ok(RenderedBundle {
        version: VERSION,
        binding: binding.id.clone(),
        manifest_sha256,
        manifest_json,
        files,
    })
}

/// Canonical role-to-route mapping embedded from `templates/routes.json`.
pub fn role_routes() -> RoleRoutes {
    serde_json::from_str(&lf(ROUTES_JSON)).expect("valid templates/routes.json")
}

/// Extract the version token from a rendered SKILL.md header line if present.
pub fn parse_version(text: &str) -> Option<&str> {
    text.lines()
        .find_map(|line| line.strip_prefix("ModelRelay "))
        .and_then(|rest| rest.split(" | Active role:").next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Extract the binding identifier from a rendered SKILL.md header line if present.
pub fn parse_binding(text: &str) -> Option<&str> {
    text.lines()
        .find_map(|line| line.strip_prefix("ModelRelay "))
        .and_then(|rest| rest.split(" | Binding:").nth(1))
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn benchmark_is_opt_in_and_versioned() {
        let skill = render_benchmark();
        assert_eq!(parse_version(&skill.text), Some(VERSION));
        assert_eq!(skill.sha256, sha256_hex(skill.text.as_bytes()));
        assert!(!ROLES.contains(&skill.name));
    }

    #[test]
    fn sha256_matches_standard_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn generic_roles_contain_zero_vendor_or_platform_references() {
        for generic in [
            ARCHITECT_MD,
            COORDINATOR_MD,
            DEVELOPER_MD,
            DISPATCH_MD,
            SHARED_MD,
        ] {
            for forbidden in [
                "OpenCode",
                "opencode",
                ".opencode",
                "T3 Code",
                "delegate_task",
                "orchestrator_capabilities",
                "task_status",
                "childThreadId",
                "providerInstanceId",
                "LM Studio",
                "qwen-",
                "--permit-file",
                "AG help",
            ] {
                assert!(
                    !generic.contains(forbidden),
                    "generic role fragment must not mention '{forbidden}'"
                );
            }
        }
    }

    #[test]
    fn render_with_synthetic_binding_is_deterministic_and_embeds_child_hashes() {
        let binding = SkillBinding {
            id: "synthetic-platform".into(),
            worker_md: "## Synthetic worker binding\nVerify `ModelRelay {{version}}` and hash {{skills_dir}}/modelrelay-ROLE/SKILL.md.\n".into(),
            dispatcher_md: "## Synthetic dispatch\nInvoke synthetic_spawn.\n".into(),
        };
        let bundle = render_with_binding_in(&binding, ".custom/skills").unwrap();
        assert_eq!(bundle.version, VERSION);
        assert_eq!(bundle.binding, "synthetic-platform");
        assert_eq!(
            render_with_binding_in(&binding, ".custom/skills").unwrap(),
            bundle
        );
        assert_eq!(parse_version(&bundle.files[0].text), Some(VERSION));
        assert_eq!(
            parse_binding(&bundle.files[0].text),
            Some("synthetic-platform")
        );
        let manifest_val: serde_json::Value = serde_json::from_str(&bundle.manifest_json).unwrap();
        assert_eq!(manifest_val["schema"], 1);
        assert_eq!(manifest_val["version"], VERSION);
        assert!(manifest_val.get("channel").is_none());
        assert!(manifest_val.get("generation").is_none());

        let architect = &bundle.files[0].text;
        let coordinator = &bundle.files[1].text;
        let developer = &bundle.files[2].text;
        assert!(architect.contains(&format!("READY Architect {VERSION}")));
        assert!(developer.contains(&format!("ModelRelay {VERSION}")));
        assert!(!developer.contains("{{version}}"));
        assert!(architect.contains(&bundle.files[1].sha256));
        assert!(architect.contains(&bundle.files[2].sha256));
        assert!(developer.contains(".custom/skills/modelrelay-ROLE/SKILL.md"));
        assert!(!developer.contains("{{skills_dir}}"));
        assert!(architect.contains("synthetic_spawn"));
        assert!(coordinator.contains("synthetic_spawn"));
        assert!(!developer.contains("synthetic_spawn"));
        assert!(architect.contains("mr_plan"));
        assert!(architect.contains("mr_close"));
        assert!(architect.contains("accept_settled"));
        assert!(architect.contains("amend_scope"));
        for role in [architect, coordinator, developer] {
            assert!(role.contains("Never discard local changes"));
        }
        assert!(architect.contains("git stash push --include-untracked"));
        assert!(architect.contains("git stash apply --index <stash-oid>"));
        assert!(architect.contains("Abandonment never authorizes cleanup"));
        assert!(!architect.contains("reset the working tree cleanly"));
        assert!(coordinator.contains("replace_pre_ready"));
        assert!(developer.contains("mr_submit"));
        assert!(developer.contains("sync_worktree"));
        assert_eq!(role_routes().coordinator, "modelrelay/developer");
        assert_eq!(role_routes().research.coordinator, "modelrelay/architect");
    }

    #[test]
    fn safe_skills_dir_rejects_unsafe_paths() {
        assert!(safe_skills_dir(".agents/skills"));
        assert!(safe_skills_dir("skills"));
        for bad in [
            "",
            "../skills",
            "a/../b",
            "/abs/skills",
            r"\abs\skills",
            r"a\b",
            "C:skills",
            "-Path",
            "a//b",
            "a b",
            "a;b",
        ] {
            assert!(!safe_skills_dir(bad), "expected '{bad}' to be rejected");
        }
        let binding = SkillBinding {
            id: "synthetic-platform".into(),
            worker_md: "worker".into(),
            dispatcher_md: "dispatch".into(),
        };
        assert!(render_with_binding_in(&binding, "../bad").is_err());
    }
}

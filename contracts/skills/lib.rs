//! Compile-time embedded role skill renderer and SHA-256 digests.
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const VERSION: &str = "v3.2";
pub const ROLES: [&str; 3] = [
    "modelrelay-architect",
    "modelrelay-coordinator",
    "modelrelay-developer",
];

const ARCHITECT_MD: &str = include_str!("../../roles/architect.md");
const COORDINATOR_MD: &str = include_str!("../../roles/coordinator.md");
const DEVELOPER_MD: &str = include_str!("../../roles/developer.md");
const DISPATCH_MD: &str = include_str!("../../roles/dispatch.md");
const ROUTES_JSON: &str = include_str!("../../roles/routes.json");
const SHARED_MD: &str = include_str!("../../roles/shared.md");
const T3_OPENCODE_MD: &str = include_str!("../../roles/t3-opencode.md");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillFile {
    pub name: &'static str,
    pub text: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderedBundle {
    pub version: &'static str,
    pub manifest_sha256: String,
    pub manifest_json: String,
    pub files: [SkillFile; 3],
}

fn lf(raw: &str) -> String {
    raw.replace("\r\n", "\n")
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
    for block in padded.chunks_exact(64) {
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

pub fn render() -> RenderedBundle {
    let routes: Value = serde_json::from_str(&lf(ROUTES_JSON)).expect("valid roles/routes.json");
    let route = |key: &str| routes[key].as_str().expect("string route");
    let research = |key: &str| {
        routes["research"][key]
            .as_str()
            .expect("string research route")
    };
    assert_eq!(route("coordinator"), route("developer"));
    assert_ne!(route("architect"), route("developer"));
    assert_eq!(research("architect"), route("architect"));
    assert_eq!(research("coordinator"), route("architect"));

    let shared = lf(SHARED_MD);
    let t3_opencode = lf(T3_OPENCODE_MD);
    let (binding, dispatch) = t3_opencode
        .split_once("\n# Native T3 dispatch\n")
        .expect("t3-opencode dispatch header");
    let dispatch_md = lf(DISPATCH_MD);
    let route_table = format!(
        "## Route table\n\nImplementation\n\n\
         - Architect: {}\n\
         - Coordinator: {}\n\
         - Developer: {}\n\
         \nResearch only (no Developer)\n\n\
         - Research Architect: {}\n\
         - Research Coordinator: {}\n",
        route("architect"),
        route("coordinator"),
        route("developer"),
        research("architect"),
        research("coordinator"),
    );

    let specs = [
        (
            "developer",
            "Developer",
            "modelrelay-developer",
            "Implement one assigned task and report changes and check results.",
            lf(DEVELOPER_MD),
        ),
        (
            "coordinator",
            "Coordinator",
            "modelrelay-coordinator",
            "Dispatch ready tasks and verify all worker results before completion.",
            lf(COORDINATOR_MD),
        ),
        (
            "architect",
            "Architect",
            "modelrelay-architect",
            "Plan and verify batches or perform delegated read-only research.",
            lf(ARCHITECT_MD),
        ),
    ];

    let mut rendered: BTreeMap<&'static str, SkillFile> = BTreeMap::new();
    for (role, title, name, description, role_md) in specs {
        let mut sections = vec![
            format!("---\nname: {name}\ndescription: {description}\n---\n"),
            format!("ModelRelay {VERSION} | Active role: {title}\n"),
            shared.clone(),
            binding.to_owned(),
            route_table.clone(),
            role_md,
        ];
        if role != "developer" {
            sections.push(format!("# Native T3 dispatch\n{dispatch}"));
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
    let mut outputs = serde_json::Map::new();
    for file in &files {
        outputs.insert(
            format!("{}/SKILL.md", file.name),
            Value::String(file.sha256.clone()),
        );
    }
    let manifest = json!({
        "binding": "t3-opencode",
        "channel": "preview",
        "generation": 3,
        "outputs": outputs,
        "routes": routes,
        "schema": "v3-alpha",
        "version": VERSION,
    });
    let manifest_json = format!(
        "{}\n",
        serde_json::to_string_pretty(&manifest).expect("serialize manifest")
    );
    let manifest_sha256 = sha256_hex(manifest_json.as_bytes());
    RenderedBundle {
        version: VERSION,
        manifest_sha256,
        manifest_json,
        files,
    }
}

pub fn developer_sha256() -> String {
    render().files[2].sha256.clone()
}

/// Canonical role-to-route mapping embedded from `roles/routes.json`.
pub fn role_routes() -> Value {
    serde_json::from_str(&lf(ROUTES_JSON)).expect("valid roles/routes.json")
}

/// Extract the version token from a rendered SKILL.md header line if present.
pub fn parse_version(text: &str) -> Option<&str> {
    text.lines()
        .find_map(|line| line.strip_prefix("ModelRelay "))
        .and_then(|rest| rest.split(" | Active role:").next())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn embedded_v32_bundle_matches_exact_hashes_and_clauses() {
        let bundle = render();
        assert_eq!(bundle.version, "v3.2");
        assert_eq!(
            bundle.files[0].sha256,
            "43ae8a03a60db0126f7ab14c214faba1dac43e5107c3b1dede6e8be0bfcc225a"
        );
        assert_eq!(
            bundle.files[1].sha256,
            "938ad7a8459516ed7d2e10a837a31ea4ab3be8f88b6debaa94e17b479bd9f788"
        );
        assert_eq!(
            bundle.files[2].sha256,
            "b0e33694a2d723a6a554fd1ec66f0dff8a55aa9e8ca58bc7000441fbd9f6519e"
        );
        assert_eq!(developer_sha256(), bundle.files[2].sha256);
        assert_eq!(render(), bundle);
        assert_eq!(parse_version(&bundle.files[0].text), Some("v3.2"));

        let architect = &bundle.files[0].text;
        let coordinator = &bundle.files[1].text;
        let developer = &bundle.files[2].text;
        assert!(architect.contains(&bundle.files[1].sha256));
        assert!(architect.contains(&bundle.files[2].sha256));
        assert!(!developer.contains("delegate_task"));
        assert!(coordinator.contains("delegate_task"));
        assert!(architect.contains("AG accept-settled"));
        assert!(architect.contains("NO separate modelrelay/coordinator route"));
        assert_eq!(role_routes()["coordinator"], "modelrelay/developer");
        assert_eq!(
            role_routes()["research"]["coordinator"],
            "modelrelay/architect"
        );
        assert!(developer.contains("AG resume REF"));
        for generic in [ARCHITECT_MD, COORDINATOR_MD, DEVELOPER_MD, SHARED_MD] {
            for vendor in ["OpenCode", "T3 Code", "LM Studio", "qwen-"] {
                assert!(
                    !generic.contains(vendor),
                    "generic role fragment must not mention {vendor}"
                );
            }
        }
    }
}

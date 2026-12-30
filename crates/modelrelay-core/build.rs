use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn git_dir(repo_root: &Path) -> Option<PathBuf> {
    let dot_git = repo_root.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    if dot_git.is_file() {
        let content = fs::read_to_string(&dot_git).ok()?;
        let raw = content.trim().strip_prefix("gitdir:")?.trim();
        let candidate = PathBuf::from(raw);
        return Some(if candidate.is_absolute() {
            candidate
        } else {
            repo_root.join(candidate)
        });
    }
    None
}

fn watch_git_files(repo_root: &Path) {
    let Some(gdir) = git_dir(repo_root) else {
        return;
    };
    let head = gdir.join("HEAD");
    if head.exists() {
        println!("cargo:rerun-if-changed={}", head.display());
        if let Ok(head_text) = fs::read_to_string(&head)
            && let Some(ref_path) = head_text.trim().strip_prefix("ref:")
        {
            let target = gdir.join(ref_path.trim());
            if target.exists() {
                println!("cargo:rerun-if-changed={}", target.display());
            }
        }
    }
    for name in ["packed-refs", "index"] {
        let path = gdir.join(name);
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
}

fn git_stdout(repo_root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .current_dir(repo_root)
        .args(args)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

fn compute_build_version(pkg_version: &str, repo_root: &Path) -> String {
    let Some(sha_raw) = git_stdout(repo_root, &["rev-parse", "--short=7", "HEAD"]) else {
        return pkg_version.to_owned();
    };
    let sha = sha_raw.trim();
    if sha.is_empty() || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return pkg_version.to_owned();
    }
    let dirty =
        git_stdout(repo_root, &["status", "--porcelain"]).is_some_and(|s| !s.trim().is_empty());
    let expected_tag = format!("v{pkg_version}");
    let exact_tag = git_stdout(repo_root, &["tag", "--points-at", "HEAD"])
        .is_some_and(|tags| tags.lines().any(|t| t.trim() == expected_tag));
    if exact_tag && !dirty {
        return pkg_version.to_owned();
    }
    if dirty {
        format!("{pkg_version}+g{sha}.dirty")
    } else {
        format!("{pkg_version}+g{sha}")
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=MODELRELAY_BUILD_METADATA");
    let pkg_version = env!("CARGO_PKG_VERSION");
    let mode = env::var("MODELRELAY_BUILD_METADATA").ok();
    if mode.as_deref() == Some("none") {
        println!("cargo:rustc-env=MODELRELAY_BUILD_VERSION={pkg_version}");
        return;
    }
    let is_debug = env::var("PROFILE").as_deref() == Ok("debug");
    if is_debug && mode.as_deref() != Some("git") {
        // Avoid watching `.git/*` in debug/test builds so routine commits and staging
        // do not invalidate `modelrelay-core` and balloon `target/debug/` caches.
        // Emits valid SemVer 2.0.0 build metadata so `is_dev_build()` stays true.
        println!("cargo:rustc-env=MODELRELAY_BUILD_VERSION={pkg_version}+dev");
        return;
    }
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    watch_git_files(&repo_root);
    let build_version = compute_build_version(pkg_version, &repo_root);
    println!("cargo:rustc-env=MODELRELAY_BUILD_VERSION={build_version}");
}

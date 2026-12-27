//! Decoupled ModelRelay agent workflow engine and strict MCP JSON-RPC 2.0 stdio server.
//! Zero coupling into core scheduler, proxy, or hardware supervisor internals; relay capacity
//! is queried strictly over loopback `GET /status` and fails closed to capacity `1`.
pub mod capacity;
pub mod contract;
pub mod engine;
pub mod mcp;
pub mod preview;
pub mod project_settings;
pub mod scope;
pub mod store;

use std::{fs, io::Write, path::Path, process::Command};

pub type Result<T> = std::result::Result<T, &'static str>;

pub fn require(ok: bool, code: &'static str) -> Result<()> {
    if ok { Ok(()) } else { Err(code) }
}

/// Trim trailing forward slashes from a repo-relative path (e.g. `"original/"` -> `"original"`).
pub fn normalize_rel_path(p: &str) -> String {
    let trimmed = p.trim_end_matches('/');
    if trimmed.is_empty() {
        p.to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub fn safe(p: &str) -> bool {
    p.is_ascii()
        && p.split('/').all(|s| {
            !matches!(s, "" | "." | "..")
                && !s.eq_ignore_ascii_case(".git")
                && !s.ends_with(['.', ' '])
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._- +()".contains(&c))
        })
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn git_in(project: &Path, args: &[&str]) -> Result<String> {
    let bytes = git_bytes_in(project, args)?;
    String::from_utf8(bytes).map_err(|_| "encoding")
}

pub fn git_bytes_in(project: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let mut cmd = Command::new("git");
    cmd.current_dir(project)
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false"])
        .args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().map_err(|_| "git")?;
    require(out.status.success(), "git")?;
    Ok(out.stdout)
}

// Drain stdout concurrently with the path list to avoid filling either pipe.
pub fn git_input_bytes_in(
    project: &Path,
    args: &[&str],
    input: &[u8],
    no_match: bool,
) -> Result<Vec<u8>> {
    use std::process::Stdio;
    let mut cmd = Command::new("git");
    cmd.current_dir(project)
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false"])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().map_err(|_| "git")?;
    let mut stdin = child.stdin.take().ok_or("pipe")?;
    let out = std::thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(input));
        let out = child.wait_with_output().map_err(|_| "git")?;
        writer.join().map_err(|_| "pipe")?.map_err(|_| "pipe")?;
        Ok(out)
    })?;
    require(
        out.status.success() || (no_match && out.status.code() == Some(1) && out.stdout.is_empty()),
        "git",
    )?;
    Ok(out.stdout)
}

pub fn git_input_in(project: &Path, args: &[&str], input: &[u8], no_match: bool) -> Result<String> {
    let bytes = git_input_bytes_in(project, args, input, no_match)?;
    String::from_utf8(bytes).map_err(|_| "encoding")
}

pub fn pin_in(project: &Path, bytes: &[u8]) -> Result<String> {
    Ok(
        git_input_in(project, &["hash-object", "--stdin"], bytes, false)?
            .trim()
            .into(),
    )
}

pub fn regular_in(project: &Path, path: &str) -> Result<()> {
    for p in Path::new(path)
        .ancestors()
        .filter(|p| !p.as_os_str().is_empty())
    {
        let full = project.join(p);
        match fs::symlink_metadata(&full) {
            Ok(m) => {
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    require(m.file_attributes() & 0x400 == 0, "reparse")?;
                }
                require(
                    !m.is_symlink()
                        && (if p == Path::new(path) {
                            m.is_file()
                        } else {
                            m.is_dir()
                        }),
                    "link-or-type",
                )?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err("metadata"),
        }
    }
    Ok(())
}

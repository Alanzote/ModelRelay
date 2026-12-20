use std::{fs, io::Write, path::Path, process::Command};
pub type Result<T> = std::result::Result<T, &'static str>;
pub fn require(ok: bool, code: &'static str) -> Result<()> {
    if ok { Ok(()) } else { Err(code) }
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
pub fn git(args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .args(["--no-optional-locks", "-c", "core.fsmonitor=false"])
        .args(args)
        .output()
        .map_err(|_| "git")?;
    require(out.status.success(), "git")?;
    String::from_utf8(out.stdout).map_err(|_| "encoding")
}
// Drain stdout concurrently with the path list to avoid filling either pipe.
pub fn git_input(args: &[&str], input: &[u8], no_match: bool) -> Result<String> {
    use std::process::Stdio;
    let mut child = Command::new("git")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "git")?;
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
    String::from_utf8(out.stdout).map_err(|_| "encoding")
}

pub fn pin(bytes: &[u8]) -> Result<String> {
    Ok(git_input(&["hash-object", "--stdin"], bytes, false)?
        .trim()
        .into())
}

pub fn regular(path: &str) -> Result<()> {
    for p in Path::new(path)
        .ancestors()
        .filter(|p| !p.as_os_str().is_empty())
    {
        match fs::symlink_metadata(p) {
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

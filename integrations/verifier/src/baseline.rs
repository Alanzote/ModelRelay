//! Freeze ignored content without a writable sidecar or storing file contents.
//! The index and tracked diff are checked separately in the caller.
use super::{Change, Plan, Result, git, git_input, require};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

fn collect(
    dir: &Path,
    indexed: &BTreeSet<&str>,
    paths: &mut BTreeMap<String, Option<String>>,
) -> Result<()> {
    for entry in fs::read_dir(dir).map_err(|_| "inventory")? {
        let entry = entry.map_err(|_| "inventory")?;
        let path = entry.path();
        let relative = path.strip_prefix(".").map_err(|_| "inventory")?;
        if relative == Path::new(".git") {
            continue;
        }
        let name = relative
            .to_str()
            .ok_or("encoding")?
            .replace(std::path::MAIN_SEPARATOR, "/");
        require(
            !name.contains(['\r', '\n', '\\']) && !name.starts_with('"'),
            "unsupported-path",
        )?;
        if indexed.contains(name.as_str()) {
            continue;
        }
        let meta = fs::symlink_metadata(&path).map_err(|_| "metadata")?;
        #[cfg(windows)]
        let linked = {
            use std::os::windows::fs::MetadataExt;
            meta.file_attributes() & 0x400 != 0
        };
        #[cfg(not(windows))]
        let linked = meta.is_symlink();
        if linked {
            let target = fs::read_link(&path).map_err(|_| "reparse")?;
            paths.insert(name, Some(target.to_str().ok_or("encoding")?.to_owned()));
        } else if meta.is_dir() {
            collect(&path, indexed, paths)?;
        } else {
            require(meta.is_file(), "unsupported-file")?;
            paths.insert(name, None);
        }
    }
    Ok(())
}

pub(super) fn observe(
    plans: &[Plan],
    actual: &mut BTreeSet<Change>,
) -> Result<BTreeMap<String, String>> {
    let index = git(&["ls-files", "--cached", "-z"])?;
    let indexed = index.split_terminator('\0').collect();
    let mut paths = BTreeMap::new();
    collect(Path::new("."), &indexed, &mut paths)?;
    let mut snapshot = BTreeMap::new();
    if paths.is_empty() {
        return Ok(snapshot);
    }
    let mut names = String::new();
    for name in paths.keys() {
        names.push_str(name);
        names.push('\0');
    }
    let ignored = git_input(
        &["check-ignore", "--no-index", "--stdin", "-z"],
        names.as_bytes(),
        true,
    )?;
    let ignored: BTreeSet<_> = ignored.split_terminator('\0').collect();
    let mut files = Vec::new();
    let mut input = String::new();
    for (path, link) in paths {
        let change = Change {
            op: "create".into(),
            path,
        };
        // A grant to create a file never authorizes overwriting an ignored one.
        // Require absence at preflight and account for it normally at result.
        if !ignored.contains(change.path.as_str()) || plans.iter().any(|p| p.grant(&change).is_ok())
        {
            actual.insert(change);
        } else if let Some(target) = link {
            snapshot.insert(change.path, format!("link:{target}"));
        } else {
            input.push_str(&change.path);
            input.push('\n');
            files.push(change.path);
        }
    }
    if !files.is_empty() {
        // Raw Git blob hashes, without filters, object writes or per-file processes.
        let hashes = git_input(
            &["hash-object", "--no-filters", "--stdin-paths"],
            input.as_bytes(),
            false,
        )?;
        require(hashes.lines().count() == files.len(), "inventory")?;
        for (name, hash) in files.into_iter().zip(hashes.lines()) {
            snapshot.insert(name, hash.into());
        }
    }
    Ok(snapshot)
}

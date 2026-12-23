//! Opt-in text previews only. Keep payloads out of normal task and review output.
use crate::{contract::Task, regular_in, scope::Delta};
use std::{collections::BTreeMap, fs, path::Path};

pub type Images = BTreeMap<String, String>;

pub fn capture_in(project: &Path, t: &Task) -> Images {
    let mut texts = Images::new();
    for name in &t.preview_paths {
        if regular_in(project, name).is_err() {
            continue;
        }
        let path = project.join(name);
        if let Ok(meta) = path.metadata()
            && meta.len() <= 32768
            && let Ok(text) = fs::read_to_string(&path)
            && !text.contains('\0')
            && text.len() <= 32768
        {
            texts.insert(name.clone(), text);
        }
    }
    texts
}

fn lines(text: &str, sign: char) -> String {
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        out.push(sign);
        out.push_str(line);
        if !line.ends_with('\n') {
            out.push_str("\n\\ No newline at end of file\n");
        }
    }
    out
}

pub fn patch(c: &Delta, before: &Images, after: &Images) -> Option<String> {
    let p = &c.path;
    let (a, x) = if c.op == "create" {
        ("/dev/null".into(), "")
    } else {
        (format!("a/{p}"), before.get(p)?.as_str())
    };
    let (b, y) = if c.op == "delete" {
        ("/dev/null".into(), "")
    } else {
        (format!("b/{p}"), after.get(p)?.as_str())
    };
    let range = |s: &str| format!("{},{}", usize::from(!s.is_empty()), s.lines().count());
    Some(format!(
        "--- {a}\n+++ {b}\n@@ -{} +{} @@\n{}{}",
        range(x),
        range(y),
        lines(x, '-'),
        lines(y, '+')
    ))
}

use std::{env, fs, path::PathBuf, process::Command};

fn resource_compiler() -> PathBuf {
    let arch = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => "x64",
    };
    if let Some(bin) = env::var_os("WindowsSdkVerBinPath") {
        let rc = PathBuf::from(bin).join(arch).join("rc.exe");
        if rc.is_file() {
            return rc;
        }
    }
    // Ordinary shells lack the Developer Prompt's SDK environment.
    let root = env::var_os("WindowsSdkDir").map(PathBuf::from).or_else(|| {
        env::var_os("ProgramFiles(x86)").map(|p| PathBuf::from(p).join("Windows Kits/10"))
    });
    root.and_then(|p| fs::read_dir(p.join("bin")).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let version = entry
                .file_name()
                .to_str()?
                .split('.')
                .map(str::parse::<u32>)
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            let rc = entry.path().join(arch).join("rc.exe");
            rc.is_file().then_some((version, rc))
        })
        .max_by_key(|(version, _)| version.clone())
        .map_or_else(|| PathBuf::from("rc.exe"), |(_, rc)| rc)
}

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }
    for key in [
        "WindowsSdkVerBinPath",
        "WindowsSdkDir",
        "ProgramFiles(x86)",
        "PATH",
    ] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    for input in [
        "Cargo.toml",
        "resources/windows/modelrelay.ico",
        "resources/windows/application.rc",
        "resources/windows/tray.rc",
        "resources/windows/busy.ico",
        "resources/windows/pending.ico",
        "resources/windows/error.ico",
        "resources/windows/stopped.ico",
    ] {
        println!("cargo:rerun-if-changed={input}");
    }

    let rc = resource_compiler();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let version = env!("CARGO_PKG_VERSION");
    let [major, minor, patch] = [
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH"),
    ]
    .map(|part| {
        part.parse::<u16>()
            .expect("VERSIONINFO requires 16-bit components")
    });

    for (stem, description) in [
        ("modelrelay", "ModelRelay command-line interface"),
        ("modelrelay-tray", "ModelRelay tray launcher"),
    ] {
        let source = out.join(format!("{stem}.rc"));
        let resource = out.join(format!("{stem}.res"));
        let mut script = include_str!("resources/windows/application.rc")
            .replace("@NUMERIC@", &format!("{major},{minor},{patch},0"))
            .replace("@VERSION@", version)
            .replace("@STEM@", stem)
            .replace("@DESCRIPTION@", description);
        if stem == "modelrelay" {
            script.push('\n');
            script.push_str(include_str!("resources/windows/tray.rc"));
        }
        fs::write(&source, script).unwrap();
        let status = Command::new(&rc)
            .current_dir("resources/windows")
            .args(["/nologo", "/fo"])
            .arg(&resource)
            .arg(&source)
            .status()
            .expect("could not launch Windows SDK rc.exe");
        assert!(status.success(), "rc.exe failed for {stem}");
        println!("cargo:rustc-link-arg-bin={stem}={}", resource.display());
    }
}

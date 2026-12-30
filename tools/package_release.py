#!/usr/bin/env python3
"""Build and package a clean-machine portable ModelRelay release bundle (W02).

Produces:
  - modelrelay-v<version>-<target>.zip   (portable layout with LICENSE/NOTICE/README,
                                          bundled first-party plugins, pre-generated
                                          plugins/pins.json, and initial update-state/receipt.json)
  - release-manifest.json                (schema: 1, CHANGELOG-extracted release_notes,
                                          archive & per-file SHA-256 digests)
  - SHA256SUMS                           (standard SHA-256 verification file)

Optionally runs `--smoke-test` to unpack the archive into an isolated temp directory
outside the repository and verify `--version`, `plugins --json`, `update status --json`,
redistributed license files, and (on Windows) PE VERSIONINFO & icon resources.
"""
from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path
from typing import Dict, List, Sequence, Tuple

REPO_ROOT = Path(__file__).resolve().parent.parent
IS_WINDOWS = sys.platform == "win32"
EXE_SUFFIX = ".exe" if IS_WINDOWS else ""
DEFAULT_REPO = "Alanzote/ModelRelay"


def detect_target_triple() -> str:
    machine = platform.machine().lower()
    arch = "aarch64" if machine in ("arm64", "aarch64") else "x86_64"
    if sys.platform == "win32":
        return f"windows-{arch}"
    if sys.platform == "darwin":
        return f"macos-{arch}"
    return f"linux-{arch}"


def write_utf8_lf(path: Path, text: str) -> None:
    path.write_bytes(text.replace("\r\n", "\n").encode("utf-8"))


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def run_cmd(
    cmd: Sequence[str],
    *,
    cwd: Path = REPO_ROOT,
    capture: bool = False,
    env: Dict[str, str] | None = None,
) -> subprocess.CompletedProcess:
    proc = subprocess.run(
        list(cmd),
        cwd=cwd,
        capture_output=capture,
        text=True,
        check=False,
        env=env,
    )
    if proc.returncode != 0:
        if capture:
            if proc.stdout:
                print(proc.stdout, end="")
            if proc.stderr:
                print(proc.stderr, end="", file=sys.stderr)
        raise SystemExit(f"Command failed (exit {proc.returncode}): {' '.join(cmd)}")
    return proc


def read_workspace_version() -> str:
    raw = (REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8")
    m = re.search(r'(?m)^version\s*=\s*"([^"]+)"', raw)
    if not m:
        raise SystemExit("Unable to read workspace version from Cargo.toml")
    return m.group(1)


def assert_no_unconsumed_changelog_fragments(
    version: str, repo_root: Path = REPO_ROOT
) -> None:
    fragments_dir = repo_root / "docs" / "changelog.d"
    if not fragments_dir.exists():
        return
    leftover = sorted(
        p.name for p in fragments_dir.iterdir() if p.name != "README.md"
    )
    if leftover:
        joined = ", ".join(leftover)
        raise SystemExit(
            f"docs/changelog.d/ still contains {len(leftover)} unconsumed fragment(s) ({joined}); "
            f"run 'python -B tools/version.py changelog {version}' to roll them into CHANGELOG.md and clean docs/changelog.d/ before packaging."
        )


def extract_changelog_section(version: str) -> str:
    raw = (REPO_ROOT / "CHANGELOG.md").read_text(encoding="utf-8")
    pattern = re.compile(
        rf"(?ms)^##\s+\[{re.escape(version)}\][^\n]*\n(.*?)(?=^##\s+\[|\Z)"
    )
    m = pattern.search(raw)
    if not m:
        raise SystemExit(
            f"CHANGELOG.md does not contain a '## [{version}]' section; update CHANGELOG.md before packaging."
        )
    notes = m.group(1).strip()
    if not notes:
        raise SystemExit(f"CHANGELOG.md section '## [{version}]' is empty.")
    return notes


def build_release_binaries(offline: bool) -> None:
    off = ["--offline"] if offline else []
    run_cmd([
        "cargo", "build", "--release", "--locked", *off,
        "-p", "modelrelay-cli", "-p", "modelrelay-tray",
        "--target-dir", "target",
    ])
    run_cmd([
        "cargo", "build", "--release", "--locked", *off,
        "--manifest-path", "plugins/lmstudio-backend/Cargo.toml",
        "--target-dir", "local/lmstudio-plugin",
        "--bins",
    ])
    run_cmd([
        "cargo", "build", "--release", "--locked", *off,
        "--manifest-path", "plugins/opencode-provider/Cargo.toml",
        "--target-dir", "local/opencode-provider-build",
    ])
    run_cmd([
        "cargo", "build", "--release", "--locked", *off,
        "--manifest-path", "plugins/t3-code/Cargo.toml",
        "--target-dir", "local/t3-code-build",
    ])


def verify_windows_resources(directory: Path) -> None:
    if not IS_WINDOWS:
        return
    shell = shutil.which("powershell") or shutil.which("pwsh")
    if not shell:
        raise SystemExit("powershell/pwsh required for windows_resources.ps1")
    # Clear inherited PSModulePath so Windows PowerShell 5.1 never inherits a pwsh 7 module path.
    env = {k: v for k, v in os.environ.items() if k.lower() != "psmodulepath"}
    run_cmd(
        [
            shell, "-NoProfile", "-ExecutionPolicy", "Bypass",
            "-File", str(REPO_ROOT / "tests/offline/windows_resources.ps1"),
            "-Directory", str(directory),
        ],
        env=env,
    )


def render_readme_first(version: str, repo: str) -> str:
    return (
        f"ModelRelay v{version} (Portable Release)\n"
        f"========================================\n\n"
        "Quick Start:\n"
        "  1. Extract this archive into a user-writable folder (no admin rights required).\n"
        "  2. Double-click modelrelay-tray.exe (or run `modelrelay tray`) to open the\n"
        "     5-step Initial Setup wizard.\n"
        "  3. Bundled first-party plugins (lmstudio, opencode, t3-code) are pre-pinned\n"
        "     by SHA-256 in plugins/pins.json. Any third-party plugin added later stays\n"
        "     inert until explicitly approved.\n"
        "  4. Verify your installation offline anytime with `modelrelay doctor`.\n"
        "  5. Check for signed releases manually with `modelrelay update check`.\n\n"
        "Documentation, Supported Versions & Source:\n"
        f"  https://github.com/{repo}\n\n"
        "Licensing:\n"
        "  Dual-licensed under MIT (LICENSE-MIT) or Apache-2.0 (LICENSE-APACHE).\n"
        "  Third-party notices are included in NOTICE.\n"
    )


def package_release(
    version: str,
    channel: str,
    target_triple: str,
    out_dir: Path,
    repo: str,
    skip_build: bool,
    offline: bool,
    smoke_test: bool,
) -> Path:
    run_cmd([sys.executable, "-B", str(REPO_ROOT / "tools/version.py"), "check"])
    ws_ver = read_workspace_version()
    if version != ws_ver:
        raise SystemExit(
            f"Requested --version {version} does not match Cargo.toml workspace version {ws_ver}"
        )

    assert_no_unconsumed_changelog_fragments(version)
    release_notes = extract_changelog_section(version)

    if not skip_build:
        build_release_binaries(offline)

    if IS_WINDOWS:
        verify_windows_resources(REPO_ROOT / "target/release")

    cli_name = f"modelrelay{EXE_SUFFIX}"
    tray_name = f"modelrelay-tray{EXE_SUFFIX}"

    core_sources: List[Tuple[str, Path]] = [
        (cli_name, REPO_ROOT / "target/release" / cli_name),
        (tray_name, REPO_ROOT / "target/release" / tray_name),
    ]

    plugin_specs = [
        {
            "id": "lmstudio",
            "manifest": REPO_ROOT / "plugins/lmstudio-backend/plugin.json",
            "exe_name": f"lmstudio-backend{EXE_SUFFIX}",
            "files": [
                ("plugin.json", REPO_ROOT / "plugins/lmstudio-backend/plugin.json"),
                ("observer.json", REPO_ROOT / "plugins/lmstudio-backend/observer.json"),
                (f"lmstudio-backend{EXE_SUFFIX}", REPO_ROOT / "local/lmstudio-plugin/release" / f"lmstudio-backend{EXE_SUFFIX}"),
                (f"lmstudio-observer{EXE_SUFFIX}", REPO_ROOT / "local/lmstudio-plugin/release" / f"lmstudio-observer{EXE_SUFFIX}"),
            ],
        },
        {
            "id": "opencode",
            "manifest": REPO_ROOT / "plugins/opencode-provider/plugin.json",
            "exe_name": f"opencode-provider{EXE_SUFFIX}",
            "files": [
                ("plugin.json", REPO_ROOT / "plugins/opencode-provider/plugin.json"),
                (f"opencode-provider{EXE_SUFFIX}", REPO_ROOT / "local/opencode-provider-build/release" / f"opencode-provider{EXE_SUFFIX}"),
            ],
        },
        {
            "id": "t3-code",
            "manifest": REPO_ROOT / "plugins/t3-code/plugin.json",
            "exe_name": f"t3-code{EXE_SUFFIX}",
            "files": [
                ("plugin.json", REPO_ROOT / "plugins/t3-code/plugin.json"),
                (f"t3-code{EXE_SUFFIX}", REPO_ROOT / "local/t3-code-build/release" / f"t3-code{EXE_SUFFIX}"),
            ],
        },
    ]

    out_dir.mkdir(parents=True, exist_ok=True)
    archive_name = f"modelrelay-v{version}-{target_triple}.zip"
    archive_path = out_dir / archive_name

    with tempfile.TemporaryDirectory(prefix="mr-release-stage-") as tmp:
        stage = Path(tmp) / "portable"
        stage.mkdir(parents=True, exist_ok=True)

        core_entries: List[Dict[str, object]] = []
        tracked_core_files: Dict[str, str] = {}
        for rel, src in core_sources:
            if not src.is_file():
                raise SystemExit(f"Missing built core binary: {src}")
            dst = stage / rel
            shutil.copy2(src, dst)
            h = sha256_file(dst)
            core_entries.append({"path": rel, "sha256": h, "size": dst.stat().st_size})
            tracked_core_files[rel] = h

        # Redistributed open-source license & notice files
        for doc_name in ("LICENSE-MIT", "LICENSE-APACHE", "NOTICE"):
            src = REPO_ROOT / doc_name
            if not src.is_file():
                raise SystemExit(f"Missing required redistribution file: {src}")
            shutil.copy2(src, stage / doc_name)
        write_utf8_lf(stage / "README-FIRST.txt", render_readme_first(version, repo))

        # Stage bundled first-party plugins + build pins.json + manifest plugin entries
        pins_map: Dict[str, Dict[str, str]] = {}
        manifest_plugins: List[Dict[str, object]] = []
        tracked_plugins: Dict[str, Dict[str, object]] = {}

        for spec in plugin_specs:
            pid = str(spec["id"])
            manifest_data = json.loads(Path(spec["manifest"]).read_text(encoding="utf-8"))
            pdir = stage / "plugins" / pid
            pdir.mkdir(parents=True, exist_ok=True)

            file_entries: List[Dict[str, object]] = []
            file_hashes: Dict[str, str] = {}
            for fname, src in spec["files"]:
                if not src.is_file():
                    raise SystemExit(f"Missing built plugin artifact: {src}")
                dst = pdir / fname
                shutil.copy2(src, dst)
                rel = f"plugins/{pid}/{fname}"
                h = sha256_file(dst)
                file_entries.append({"path": rel, "sha256": h, "size": dst.stat().st_size})
                file_hashes[rel] = h

            manifest_rel = f"plugins/{pid}/plugin.json"
            exe_rel = f"plugins/{pid}/{spec['exe_name']}"
            manifest_sha = file_hashes[manifest_rel]
            exe_sha = file_hashes[exe_rel]

            pins_map[pid] = {
                "kind": manifest_data["kind"],
                "manifest_sha256": manifest_sha,
                "executable_sha256": exe_sha,
            }
            manifest_plugins.append({
                "id": pid,
                "kind": manifest_data["kind"],
                "version": manifest_data["version"],
                "manifest_path": manifest_rel,
                "manifest_sha256": manifest_sha,
                "executable_path": exe_rel,
                "executable_sha256": exe_sha,
                "files": file_entries,
            })
            tracked_plugins[pid] = {
                "id": pid,
                "kind": manifest_data["kind"],
                "version": manifest_data["version"],
                "manifest_sha256": manifest_sha,
                "executable_sha256": exe_sha,
                "files": file_hashes,
            }

        pins_doc = {"schema": 1, "plugins": pins_map}
        write_utf8_lf(stage / "plugins" / "pins.json", json.dumps(pins_doc, indent=2) + "\n")

        # Initial clean-machine ownership receipt (update-state/receipt.json)
        now_s = int(dt.datetime.now(dt.timezone.utc).timestamp())
        receipt_dir = stage / "update-state"
        receipt_dir.mkdir(parents=True, exist_ok=True)
        receipt_doc = {
            "schema": 1,
            "version": version,
            "channel": channel,
            "transaction": 1,
            "applied_at_unix_s": now_s,
            "tracked_files": tracked_core_files,
            "tracked_plugins": tracked_plugins,
        }
        write_utf8_lf(receipt_dir / "receipt.json", json.dumps(receipt_doc, indent=2) + "\n")

        # Create deterministic zip archive
        if archive_path.exists():
            archive_path.unlink()
        all_files = sorted(p for p in stage.rglob("*") if p.is_file())
        with zipfile.ZipFile(archive_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
            for path in all_files:
                arcname = path.relative_to(stage).as_posix()
                zf.write(path, arcname=arcname)

    archive_sha = sha256_file(archive_path)
    archive_size = archive_path.stat().st_size
    tag = f"v{version}"
    published_at = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")

    manifest_obj = {
        "schema": 1,
        "version": version,
        "tag": tag,
        "channel": channel,
        "published_at": published_at,
        "release_url": f"https://github.com/{repo}/releases/tag/{tag}",
        "release_notes": release_notes,
        "compat": {
            "min_updater_version": "0.1.0",
            "config_schema": 1,
            "plugin_host_protocol": 1,
        },
        "targets": {
            target_triple: {
                "archive_name": archive_name,
                "archive_url": f"https://github.com/{repo}/releases/download/{tag}/{archive_name}",
                "archive_size": archive_size,
                "archive_sha256": archive_sha,
                "core_files": core_entries,
                "plugins": manifest_plugins,
            }
        },
    }
    manifest_path = out_dir / "release-manifest.json"
    write_utf8_lf(manifest_path, json.dumps(manifest_obj, indent=2) + "\n")
    manifest_sha = sha256_file(manifest_path)

    write_utf8_lf(out_dir / "RELEASE_NOTES.md", release_notes + "\n")

    sums_lines = [
        f"{archive_sha}  {archive_name}",
        f"{manifest_sha}  release-manifest.json",
    ]
    write_utf8_lf(out_dir / "SHA256SUMS", "\n".join(sums_lines) + "\n")

    print(f"Packaged {archive_path} ({archive_size} bytes, sha256 {archive_sha[:12]}...)")
    print(f"Wrote    {manifest_path} (sha256 {manifest_sha[:12]}...)")

    if smoke_test:
        run_unpack_smoke_test(archive_path, version)

    return archive_path


def run_unpack_smoke_test(archive_path: Path, expected_version: str) -> None:
    print(f"=== W02 clean-machine unpack smoke test: {archive_path.name} ===", flush=True)
    with tempfile.TemporaryDirectory(prefix="mr-w02-smoke-") as tmp:
        unpack_dir = Path(tmp) / "ModelRelay"
        unpack_dir.mkdir(parents=True, exist_ok=True)
        with zipfile.ZipFile(archive_path, "r") as zf:
            zf.extractall(unpack_dir)

        for req in ("LICENSE-MIT", "LICENSE-APACHE", "NOTICE", "README-FIRST.txt"):
            if not (unpack_dir / req).is_file():
                raise SystemExit(f"Smoke test failed: missing {req} in unpacked archive")
        if (unpack_dir / "config").exists():
            raise SystemExit("Smoke test failed: clean-machine archive must not ship config/")

        cli = unpack_dir / f"modelrelay{EXE_SUFFIX}"
        ver_out = run_cmd([str(cli), "--version"], cwd=unpack_dir, capture=True).stdout.strip()
        if expected_version not in ver_out:
            raise SystemExit(f"Smoke test failed: unexpected --version '{ver_out}'")

        plugins_raw = run_cmd([str(cli), "plugins", "--json"], cwd=unpack_dir, capture=True).stdout
        plugins_data = json.loads(plugins_raw)
        approved = [p for p in plugins_data if p.get("status") == "pinned_and_verified"]
        if len(approved) != 3:
            raise SystemExit(f"Smoke test failed: expected 3 approved bundled plugins, got {len(approved)}")

        status_raw = run_cmd(
            [str(cli), "update", "status", "--json"], cwd=unpack_dir, capture=True
        ).stdout
        status_data = json.loads(status_raw)
        if not status_data.get("managed_receipt") or status_data.get("receipt_version") != expected_version:
            raise SystemExit(f"Smoke test failed: invalid initial update receipt: {status_data}")

        if IS_WINDOWS:
            verify_windows_resources(unpack_dir)

    print("W02 clean-machine unpack smoke test PASS", flush=True)


def main(argv: List[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Package a portable ModelRelay GitHub Release bundle.")
    parser.add_argument("--version", default=None, help="Release SemVer (defaults to Cargo.toml workspace version)")
    parser.add_argument("--channel", choices=("stable", "prerelease"), default=None)
    parser.add_argument("--target", default=None, help="Target triple (defaults to host platform)")
    parser.add_argument("--out-dir", default="local/release-dist", help="Output directory")
    parser.add_argument("--repo", default=DEFAULT_REPO, help="GitHub owner/repo")
    parser.add_argument("--skip-build", action="store_true", help="Reuse existing release binaries")
    parser.add_argument("--offline", action="store_true", help="Pass --offline to Cargo builds")
    parser.add_argument("--smoke-test", action="store_true", help="Run clean-directory unpack smoke test")
    args = parser.parse_args(argv)

    version = args.version or read_workspace_version()
    channel = args.channel or ("prerelease" if "-" in version else "stable")
    target = args.target or detect_target_triple()
    out_dir = Path(args.out_dir)
    if not out_dir.is_absolute():
        out_dir = REPO_ROOT / out_dir

    package_release(
        version=version,
        channel=channel,
        target_triple=target,
        out_dir=out_dir,
        repo=args.repo,
        skip_build=args.skip_build,
        offline=args.offline,
        smoke_test=args.smoke_test,
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

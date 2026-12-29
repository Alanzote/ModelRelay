#!/usr/bin/env python3
"""Inspect, validate, or bump ModelRelay workspace and first-party plugin versions.

Enforces ModelRelay's SemVer 2.0.0 versioning invariants:
- Workspace crates under crates/ inherit [workspace.package].version via `version.workspace = true`
  (except crates/modelrelay-plugin-sdk, whose standalone `version` must match the workspace version
  because independently compiled plugins depend on it by path).
- Each first-party plugin (and mock-backend fixture) owns an independent SemVer in its Cargo.toml
  that must match every manifest JSON (`plugin.json`, `observer.json`, `fixture.json`,
  `bench-plugin.json`) in that folder.
- Production Rust source, Markdown templates, and JSON files under crates/ and plugins/ must
  contain zero legacy `v3-alpha`, `agent-v3`, `ModelRelay v3.`, or `READY v3.` identifiers.

Examples:
    python -B tools/version.py
    python -B tools/version.py show
    python -B tools/version.py check
    python -B tools/version.py set 0.2.0 --target workspace
    python -B tools/version.py set 0.2.0 --target lmstudio
"""
from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path
from typing import Dict, List, Tuple

REPO_ROOT = Path(__file__).resolve().parent.parent

SEMVER_RE = re.compile(
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
    r"(?:-(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)"
    r"(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*))*)?"
    r"(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$"
)

CARGO_VERSION_RE = re.compile(r'(?m)^version\s*=\s*"([^"]+)"')
WORKSPACE_INHERIT_RE = re.compile(r"(?m)^version\.workspace\s*=\s*true\s*$")
LEGACY_RE = re.compile(r"v3-alpha|agent-v3|ModelRelay v3\.|READY v3\.|READY Architect v3\.")

PLUGINS: Dict[str, Tuple[str, Tuple[str, ...]]] = {
    "lmstudio": (
        "plugins/lmstudio-backend/Cargo.toml",
        (
            "plugins/lmstudio-backend/plugin.json",
            "plugins/lmstudio-backend/observer.json",
            "plugins/lmstudio-backend/fixture.json",
        ),
    ),
    "opencode": (
        "plugins/opencode-provider/Cargo.toml",
        ("plugins/opencode-provider/plugin.json",),
    ),
    "t3-code": (
        "plugins/t3-code/Cargo.toml",
        ("plugins/t3-code/plugin.json",),
    ),
    "mock-backend": (
        "tests/fixtures/mock-backend/Cargo.toml",
        (
            "tests/fixtures/mock-backend/plugin.json",
            "tests/fixtures/mock-backend/bench-plugin.json",
        ),
    ),
}


def assert_semver(value: str, context: str) -> None:
    if not SEMVER_RE.match(value):
        raise ValueError(f"Invalid SemVer '{value}' in {context}")


def read_cargo_version(rel_path: str) -> str:
    raw = (REPO_ROOT / rel_path).read_text(encoding="utf-8")
    match = CARGO_VERSION_RE.search(raw)
    if not match:
        raise ValueError(f"Missing package version in {rel_path}")
    return match.group(1)


def compute_build_version(pkg_version: str, tag_prefix: str) -> str:
    try:
        sha_proc = subprocess.run(
            ["git", "-C", str(REPO_ROOT), "rev-parse", "--short=7", "HEAD"],
            capture_output=True,
            text=True,
            check=False,
        )
    except OSError:
        return pkg_version
    if sha_proc.returncode != 0 or not sha_proc.stdout.strip():
        return pkg_version
    sha = sha_proc.stdout.strip()
    status_proc = subprocess.run(
        ["git", "-C", str(REPO_ROOT), "status", "--porcelain"],
        capture_output=True,
        text=True,
        check=False,
    )
    dirty = bool(status_proc.stdout.strip())
    tags_proc = subprocess.run(
        ["git", "-C", str(REPO_ROOT), "tag", "--points-at", "HEAD"],
        capture_output=True,
        text=True,
        check=False,
    )
    exact_tag = any(
        line.strip() == f"{tag_prefix}{pkg_version}"
        for line in tags_proc.stdout.splitlines()
    )
    if exact_tag and not dirty:
        return pkg_version
    if dirty:
        return f"{pkg_version}+g{sha}.dirty"
    return f"{pkg_version}+g{sha}"


def cmd_show() -> int:
    workspace_version = read_cargo_version("Cargo.toml")
    sdk_version = read_cargo_version("crates/modelrelay-plugin-sdk/Cargo.toml")
    build_ver = compute_build_version(workspace_version, "v")
    print(f"workspace            {workspace_version} (build: {build_ver})")
    print(f"modelrelay-plugin-sdk {sdk_version}")
    for plugin_id, (cargo_rel, _) in PLUGINS.items():
        ver = read_cargo_version(cargo_rel)
        print(f"plugin/{plugin_id:<13} {ver}")
    return 0


def cmd_set(new_version: str, target: str) -> int:
    assert_semver(new_version, "set")
    if target == "workspace":
        for rel in ("Cargo.toml", "crates/modelrelay-plugin-sdk/Cargo.toml"):
            full = REPO_ROOT / rel
            raw = full.read_text(encoding="utf-8")
            updated = re.sub(
                r'(?m)^(version\s*=\s*")[^"]+(")',
                lambda m: f"{m.group(1)}{new_version}{m.group(2)}",
                raw,
                count=1,
            )
            if updated == raw:
                print(f"unchanged: {rel} (already {new_version})")
            else:
                full.write_text(updated, encoding="utf-8")
                print(f"updated:   {rel} -> {new_version}")
        print(
            "Next: refresh Cargo.lock offline with 'cargo check --offline --workspace' "
            "and update CHANGELOG.md."
        )
        return 0

    cargo_rel, manifests = PLUGINS[target]
    cargo_full = REPO_ROOT / cargo_rel
    raw = cargo_full.read_text(encoding="utf-8")
    updated = re.sub(
        r'(?m)^(version\s*=\s*")[^"]+(")',
        lambda m: f"{m.group(1)}{new_version}{m.group(2)}",
        raw,
        count=1,
    )
    cargo_full.write_text(updated, encoding="utf-8")
    print(f"updated:   {cargo_rel} -> {new_version}")

    for m_rel in manifests:
        m_full = REPO_ROOT / m_rel
        m_raw = m_full.read_text(encoding="utf-8")
        m_updated, count = re.subn(
            r'("version"\s*:\s*")[^"]+(")',
            lambda m: f"{m.group(1)}{new_version}{m.group(2)}",
            m_raw,
            count=1,
        )
        if count == 0:
            raise ValueError(f"Manifest {m_rel} is missing a version field")
        m_full.write_text(m_updated, encoding="utf-8")
        print(f"updated:   {m_rel} -> {new_version}")

    print(f"Next: rebuild plugin '{target}' and refresh plugins/pins.json on deployment.")
    return 0


def cmd_check() -> int:
    errors: List[str] = []
    workspace_version = read_cargo_version("Cargo.toml")
    sdk_version = read_cargo_version("crates/modelrelay-plugin-sdk/Cargo.toml")

    for val, ctx in (
        (workspace_version, "Cargo.toml"),
        (sdk_version, "crates/modelrelay-plugin-sdk/Cargo.toml"),
    ):
        try:
            assert_semver(val, ctx)
        except ValueError as exc:
            errors.append(str(exc))

    if sdk_version != workspace_version:
        errors.append(
            f"crates/modelrelay-plugin-sdk/Cargo.toml version ({sdk_version}) "
            f"!= root workspace version ({workspace_version})"
        )

    crates_dir = REPO_ROOT / "crates"
    for entry in sorted(crates_dir.iterdir()):
        if not entry.is_dir() or entry.name == "modelrelay-plugin-sdk":
            continue
        manifest = entry / "Cargo.toml"
        raw = manifest.read_text(encoding="utf-8")
        if not WORKSPACE_INHERIT_RE.search(raw):
            errors.append(f"crates/{entry.name}/Cargo.toml must inherit version.workspace = true")

    for plugin_id, (cargo_rel, manifests) in PLUGINS.items():
        cargo_ver = read_cargo_version(cargo_rel)
        try:
            assert_semver(cargo_ver, cargo_rel)
        except ValueError as exc:
            errors.append(str(exc))
        for m_rel in manifests:
            m_json = json.loads((REPO_ROOT / m_rel).read_text(encoding="utf-8"))
            ver = m_json.get("version")
            if not ver or not isinstance(ver, str):
                errors.append(f"{m_rel} is missing required 'version' field")
            elif ver != cargo_ver:
                errors.append(f"{m_rel} version ({ver}) != {cargo_rel} version ({cargo_ver})")
            else:
                try:
                    assert_semver(ver, m_rel)
                except ValueError as exc:
                    errors.append(str(exc))

    for root_name in ("crates", "plugins"):
        root_dir = REPO_ROOT / root_name
        for path in sorted(root_dir.rglob("*")):
            if not path.is_file() or path.suffix not in (".rs", ".md", ".json"):
                continue
            rel = path.relative_to(REPO_ROOT)
            if any(part in ("target", "fixtures") for part in rel.parts):
                continue
            try:
                text = path.read_text(encoding="utf-8")
            except UnicodeDecodeError:
                continue
            for lineno, line in enumerate(text.splitlines(), start=1):
                if LEGACY_RE.search(line):
                    errors.append(
                        f"Legacy version identifier in {rel.as_posix()}:{lineno}: {line.strip()}"
                    )

    if errors:
        for err in errors:
            print(f"ERROR: {err}", file=sys.stderr)
        print(f"Version consistency check failed with {len(errors)} error(s)", file=sys.stderr)
        return 1

    print(
        f"Version consistency OK: workspace={workspace_version}, sdk={sdk_version}, "
        f"plugins={len(PLUGINS)} verified, 0 legacy identifiers"
    )
    return 0


def main(argv: List[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Inspect, validate, or bump ModelRelay workspace and first-party plugin versions."
    )
    sub = parser.add_subparsers(dest="command")
    sub.add_parser("show", help="Display workspace, SDK, and first-party plugin versions (default)")
    sub.add_parser("check", help="Validate SemVer consistency and zero legacy identifiers")
    set_p = sub.add_parser("set", help="Bump workspace or plugin version")
    set_p.add_argument("version", help="New SemVer 2.0.0 version string")
    set_p.add_argument(
        "--target",
        choices=("workspace", "lmstudio", "opencode", "t3-code", "mock-backend"),
        default="workspace",
        help="Version target to update (default: workspace)",
    )

    args = parser.parse_args(argv)
    if args.command in (None, "show"):
        return cmd_show()
    if args.command == "check":
        return cmd_check()
    if args.command == "set":
        return cmd_set(args.version, args.target)
    return 2


if __name__ == "__main__":
    sys.exit(main())

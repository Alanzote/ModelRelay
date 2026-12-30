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
    python -B tools/version.py changelog 0.2.0 --dry-run
    python -B tools/version.py changelog 0.2.0
"""
from __future__ import annotations

import argparse
import datetime
import json
import re
import subprocess
import sys
from pathlib import Path
from typing import Dict, List, Tuple

REPO_ROOT = Path(__file__).resolve().parent.parent

CHANGELOG_CATEGORIES: Tuple[Tuple[str, str], ...] = (
    ("added", "Added"),
    ("changed", "Changed"),
    ("deprecated", "Deprecated"),
    ("removed", "Removed"),
    ("fixed", "Fixed"),
    ("security", "Security"),
)
CHANGELOG_CATEGORY_MAP: Dict[str, str] = dict(CHANGELOG_CATEGORIES)
CHANGELOG_HEADING_TO_KEY: Dict[str, str] = {
    heading.lower(): key for key, heading in CHANGELOG_CATEGORIES
}
FRAGMENT_NAME_RE = re.compile(
    r"^[a-z0-9][a-z0-9._-]*\.(added|changed|deprecated|removed|fixed|security)\.md$"
)
ISO_DATE_RE = re.compile(r"^\d{4}-\d{2}-\d{2}$")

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
            f"and roll up docs/changelog.d/ with 'python -B tools/version.py changelog {new_version}'."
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


def normalize_fragment_text(raw: str) -> str:
    text = raw.replace("\r\n", "\n").strip()
    if not text:
        return ""
    lines = text.splitlines()
    first = lines[0].lstrip()
    if not (first.startswith("- ") or first.startswith("* ")):
        lines[0] = f"- {first}"
    return "\n".join(line.rstrip() for line in lines)


def list_changelog_fragments(
    repo_root: Path = REPO_ROOT,
) -> Tuple[List[Tuple[Path, str, str]], List[str]]:
    """Inspect docs/changelog.d/ and return `(valid_fragments, validation_errors)`.

    Each valid fragment is `(path, category_key, normalized_bullet_text)`.
    `README.md` is the directory anchor and is always ignored.
    """
    fragments_dir = repo_root / "docs" / "changelog.d"
    if not fragments_dir.exists():
        return [], []

    fragments: List[Tuple[Path, str, str]] = []
    errors: List[str] = []
    for entry in sorted(fragments_dir.iterdir(), key=lambda p: p.name.lower()):
        if entry.name == "README.md":
            continue
        rel = entry.relative_to(repo_root).as_posix()
        if not entry.is_file():
            errors.append(f"Unexpected non-file entry in docs/changelog.d/: {rel}")
            continue
        match = FRAGMENT_NAME_RE.match(entry.name)
        if not match:
            errors.append(
                f"Invalid changelog fragment filename '{rel}': expected "
                "<slug>.<added|changed|deprecated|removed|fixed|security>.md"
            )
            continue
        try:
            raw = entry.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            errors.append(f"Changelog fragment '{rel}' is not valid UTF-8")
            continue
        normalized = normalize_fragment_text(raw)
        if not normalized:
            errors.append(f"Changelog fragment '{rel}' is empty")
            continue
        fragments.append((entry, match.group(1), normalized))
    return fragments, errors


def parse_unreleased_bullets(unreleased_body: str) -> Dict[str, List[str]]:
    grouped: Dict[str, List[str]] = {key: [] for key, _ in CHANGELOG_CATEGORIES}
    current_key: str | None = None
    current_bullet: List[str] = []

    def flush() -> None:
        nonlocal current_bullet
        if current_key is not None and current_bullet:
            grouped[current_key].append("\n".join(current_bullet).rstrip())
        current_bullet = []

    for raw_line in unreleased_body.replace("\r\n", "\n").splitlines():
        heading_match = re.match(r"^###\s+([A-Za-z]+)\s*$", raw_line)
        if heading_match:
            flush()
            key = CHANGELOG_HEADING_TO_KEY.get(heading_match.group(1).lower())
            if key is None:
                raise ValueError(
                    f"Unsupported subsection '### {heading_match.group(1)}' under ## [Unreleased]"
                )
            current_key = key
            continue
        if raw_line.startswith("- ") or raw_line.startswith("* "):
            if current_key is None:
                raise ValueError(
                    "Found bullet under ## [Unreleased] before any ### <Category> heading"
                )
            flush()
            current_bullet = [raw_line.rstrip()]
        elif current_bullet and (raw_line.startswith("  ") or raw_line == ""):
            if raw_line != "":
                current_bullet.append(raw_line.rstrip())
        elif raw_line.strip():
            raise ValueError(
                f"Unexpected non-bullet content under ## [Unreleased]: {raw_line.strip()}"
            )
    flush()
    return grouped


def cmd_changelog(
    new_version: str,
    release_date: str | None = None,
    summary: str | None = None,
    dry_run: bool = False,
    repo_root: Path = REPO_ROOT,
) -> int:
    assert_semver(new_version, "changelog")
    date_str = release_date or datetime.date.today().isoformat()
    if not ISO_DATE_RE.match(date_str):
        raise ValueError(f"Invalid --date '{date_str}': expected YYYY-MM-DD")

    changelog_path = repo_root / "CHANGELOG.md"
    if not changelog_path.is_file():
        print(f"ERROR: Missing {changelog_path}", file=sys.stderr)
        return 1

    raw = changelog_path.read_text(encoding="utf-8").replace("\r\n", "\n")
    if re.search(rf"(?m)^##\s+\[{re.escape(new_version)}\](?:\s|$)", raw):
        print(
            f"ERROR: CHANGELOG.md already contains a '## [{new_version}]' section.",
            file=sys.stderr,
        )
        return 1

    unreleased_match = re.search(
        r"(?ms)(^##\s+\[Unreleased\]\s*\n)(.*?)(?=^##\s+\[|\Z)",
        raw,
    )
    if not unreleased_match:
        print("ERROR: CHANGELOG.md is missing a '## [Unreleased]' section.", file=sys.stderr)
        return 1

    fragments, errors = list_changelog_fragments(repo_root)
    if errors:
        for err in errors:
            print(f"ERROR: {err}", file=sys.stderr)
        return 1

    grouped = parse_unreleased_bullets(unreleased_match.group(2))
    for _, category, bullet in fragments:
        grouped[category].append(bullet)

    total_bullets = sum(len(items) for items in grouped.values())
    if total_bullets == 0:
        print(
            "ERROR: No changelog fragments found in docs/changelog.d/ and no entries under ## [Unreleased].",
            file=sys.stderr,
        )
        return 1

    section_lines: List[str] = [f"## [{new_version}] — {date_str}"]
    if summary and summary.strip():
        section_lines.append("")
        section_lines.append(summary.strip())
    for key, heading in CHANGELOG_CATEGORIES:
        items = grouped[key]
        if not items:
            continue
        section_lines.append("")
        section_lines.append(f"### {heading}")
        section_lines.extend(items)
    rendered_section = "\n".join(section_lines)

    if dry_run:
        print(rendered_section)
        if fragments:
            print("\nFragments to remove on apply:")
            for frag_path, _, _ in fragments:
                print(f"  - {frag_path.relative_to(repo_root).as_posix()}")
        else:
            print("\nFragments to remove on apply: (none — rolled up existing [Unreleased] entries)")
        return 0

    replacement = f"## [Unreleased]\n\n{rendered_section}\n\n"
    updated = (
        raw[: unreleased_match.start()]
        + replacement
        + raw[unreleased_match.end() :].lstrip("\n")
    )
    changelog_path.write_bytes(updated.encode("utf-8"))

    for frag_path, _, _ in fragments:
        frag_path.unlink()

    print(
        f"Updated CHANGELOG.md with ## [{new_version}] — {date_str} "
        f"({total_bullets} entry/entries; removed {len(fragments)} fragment file(s) from docs/changelog.d/)."
    )
    return 0


def cmd_check(repo_root: Path = REPO_ROOT) -> int:
    errors: List[str] = []
    workspace_version = read_cargo_version("Cargo.toml") if repo_root == REPO_ROOT else re.search(
        CARGO_VERSION_RE, (repo_root / "Cargo.toml").read_text(encoding="utf-8")
    ).group(1)
    sdk_version = read_cargo_version("crates/modelrelay-plugin-sdk/Cargo.toml") if repo_root == REPO_ROOT else re.search(
        CARGO_VERSION_RE,
        (repo_root / "crates/modelrelay-plugin-sdk/Cargo.toml").read_text(encoding="utf-8"),
    ).group(1)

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

    crates_dir = repo_root / "crates"
    for entry in sorted(crates_dir.iterdir()):
        if not entry.is_dir() or entry.name == "modelrelay-plugin-sdk":
            continue
        manifest = entry / "Cargo.toml"
        raw = manifest.read_text(encoding="utf-8")
        if not WORKSPACE_INHERIT_RE.search(raw):
            errors.append(f"crates/{entry.name}/Cargo.toml must inherit version.workspace = true")

    for plugin_id, (cargo_rel, manifests) in PLUGINS.items():
        cargo_match = CARGO_VERSION_RE.search((repo_root / cargo_rel).read_text(encoding="utf-8"))
        if not cargo_match:
            errors.append(f"Missing package version in {cargo_rel}")
            continue
        cargo_ver = cargo_match.group(1)
        try:
            assert_semver(cargo_ver, cargo_rel)
        except ValueError as exc:
            errors.append(str(exc))
        for m_rel in manifests:
            m_json = json.loads((repo_root / m_rel).read_text(encoding="utf-8"))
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
        root_dir = repo_root / root_name
        if not root_dir.exists():
            continue
        for path in sorted(root_dir.rglob("*")):
            if not path.is_file() or path.suffix not in (".rs", ".md", ".json"):
                continue
            rel = path.relative_to(repo_root)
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

    fragments, frag_errors = list_changelog_fragments(repo_root)
    errors.extend(frag_errors)

    if errors:
        for err in errors:
            print(f"ERROR: {err}", file=sys.stderr)
        print(f"Version consistency check failed with {len(errors)} error(s)", file=sys.stderr)
        return 1

    print(
        f"Version consistency OK: workspace={workspace_version}, sdk={sdk_version}, "
        f"plugins={len(PLUGINS)} verified, 0 legacy identifiers, "
        f"changelog_fragments={len(fragments)} verified"
    )
    return 0


def main(argv: List[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Inspect, validate, or bump ModelRelay workspace and first-party plugin versions."
    )
    sub = parser.add_subparsers(dest="command")
    sub.add_parser("show", help="Display workspace, SDK, and first-party plugin versions (default)")
    sub.add_parser(
        "check",
        help="Validate SemVer consistency, zero legacy identifiers, and docs/changelog.d/ fragments",
    )
    set_p = sub.add_parser("set", help="Bump workspace or plugin version")
    set_p.add_argument("version", help="New SemVer 2.0.0 version string")
    set_p.add_argument(
        "--target",
        choices=("workspace", "lmstudio", "opencode", "t3-code", "mock-backend"),
        default="workspace",
        help="Version target to update (default: workspace)",
    )
    cl_p = sub.add_parser(
        "changelog",
        help="Roll docs/changelog.d/ fragments (and [Unreleased] items) into CHANGELOG.md and delete consumed fragments",
    )
    cl_p.add_argument("version", help="Release SemVer 2.0.0 version (e.g. 0.1.2)")
    cl_p.add_argument("--date", help="Release date in YYYY-MM-DD (default: today)")
    cl_p.add_argument("--summary", help="Optional one-line release summary paragraph")
    cl_p.add_argument(
        "--dry-run",
        action="store_true",
        help="Preview the generated CHANGELOG section and fragments to delete without writing",
    )

    args = parser.parse_args(argv)
    if args.command in (None, "show"):
        return cmd_show()
    if args.command == "check":
        return cmd_check()
    if args.command == "set":
        return cmd_set(args.version, args.target)
    if args.command == "changelog":
        return cmd_changelog(
            args.version,
            release_date=args.date,
            summary=args.summary,
            dry_run=args.dry_run,
        )
    return 2


if __name__ == "__main__":
    sys.exit(main())

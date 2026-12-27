#!/usr/bin/env python3
"""Migrate legacy ModelRelay `agent-v3` (`schema: "v3-alpha"`) batch stores
to the schema-1 `batches` store format (`schema: 1`, `v31` removed).

Non-destructive by default:
- Runs in dry-run preview mode unless `--apply` is passed.
- Verifies legacy `binding` and outer `checksum` integrity before migrating.
- Copies converted JSON files and `scratch-*` directories into `--dest`,
  leaving `--source` intact as a backup.
- Refuses to overwrite existing destination entries without `--force`, and
  refuses interrupted (`pending.json`) or active/unclosed batches unless
  `--allow-active` is explicitly passed.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from typing import Any


def git_blob_sha1(data: bytes) -> str:
    header = f"blob {len(data)}\0".encode("ascii")
    return hashlib.sha1(header + data).hexdigest()


def compact_json_bytes(value: Any) -> bytes:
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def canonical_repo_key(project_path: Path) -> str:
    """Compute the exact folder key used by `modelrelay-mcp::store::store_dir_for_root`."""
    resolved = project_path.resolve()
    raw = str(resolved)
    if os.name == "nt" and not raw.startswith("\\\\?\\"):
        # Match Rust `Path::canonicalize()` verbatim prefix on Windows.
        raw = "\\\\?\\" + raw
    return git_blob_sha1(raw.encode("utf-8"))


def resolve_git_main_repo(project_path: Path) -> Path:
    proc = subprocess.run(
        ["git", "--no-optional-locks", "worktree", "list", "--porcelain"],
        cwd=str(project_path),
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode == 0:
        for line in proc.stdout.splitlines():
            if line.startswith("worktree "):
                return Path(line[len("worktree "):].strip()).resolve()
    top = subprocess.run(
        ["git", "--no-optional-locks", "rev-parse", "--show-toplevel"],
        cwd=str(project_path),
        capture_output=True,
        text=True,
        check=True,
    )
    return Path(top.stdout.strip()).resolve()


def convert_state_document(raw_bytes: bytes, *, allow_active: bool = False) -> tuple[bytes, dict[str, Any]]:
    """Verify and convert a `[checksum, state]` JSON document from `v3-alpha` to schema `1`."""
    parsed = json.loads(raw_bytes.decode("utf-8"))
    if not isinstance(parsed, list) or len(parsed) != 2 or not isinstance(parsed[0], str) or not isinstance(parsed[1], dict):
        raise ValueError("expected [checksum, state] array")

    old_checksum, state = parsed[0], parsed[1]
    actual_checksum = git_blob_sha1(compact_json_bytes(state))
    if old_checksum != actual_checksum:
        raise ValueError(f"outer checksum mismatch (recorded {old_checksum}, computed {actual_checksum})")

    plan = state.get("plan")
    if not isinstance(plan, dict):
        raise ValueError("missing plan object")

    old_binding = state.get("binding")
    actual_binding = git_blob_sha1(compact_json_bytes(plan))
    if old_binding != actual_binding:
        raise ValueError(f"plan binding mismatch (recorded {old_binding}, computed {actual_binding})")

    old_schema = plan.get("schema")
    if old_schema not in ("v3-alpha", 1):
        raise ValueError(f"unsupported plan schema: {old_schema!r}")

    if not allow_active and not state.get("closed", False):
        raise ValueError(f"batch {plan.get('batch')!r} is still active/unclosed (pass --allow-active to override)")

    plan["schema"] = 1
    new_binding = git_blob_sha1(compact_json_bytes(plan))
    state["binding"] = new_binding

    v31_stripped = 0
    records = state.get("records")
    if isinstance(records, list):
        for rec in records:
            if isinstance(rec, dict) and "v31" in rec:
                del rec["v31"]
                v31_stripped += 1

    amendments_updated = 0
    amendments = state.get("amendments")
    if isinstance(amendments, list):
        for amend in amendments:
            if isinstance(amend, dict) and amend.get("planHash") == old_binding:
                amend["planHash"] = new_binding
                amendments_updated += 1

    new_checksum = git_blob_sha1(compact_json_bytes(state))
    out_bytes = compact_json_bytes([new_checksum, state])
    summary = {
        "batch": plan.get("batch"),
        "closed": bool(state.get("closed", False)),
        "old_schema": old_schema,
        "new_schema": 1,
        "v31_stripped": v31_stripped,
        "amendments_updated": amendments_updated,
        "old_binding": old_binding,
        "new_binding": new_binding,
        "new_checksum": new_checksum,
    }
    return out_bytes, summary


def migrate_repo_dir(
    src_repo_dir: Path,
    dst_repo_dir: Path,
    *,
    apply: bool,
    force: bool,
    allow_active: bool,
) -> dict[str, Any]:
    if not src_repo_dir.is_dir():
        raise FileNotFoundError(f"source store directory not found: {src_repo_dir}")
    if (src_repo_dir / "pending.json").exists():
        raise ValueError(f"interrupted pending.json found in {src_repo_dir}; resolve before migrating")
    if dst_repo_dir.exists() and not force:
        raise FileExistsError(f"destination already exists: {dst_repo_dir} (pass --force to overwrite)")

    json_files = sorted(
        p for p in src_repo_dir.iterdir()
        if p.is_file() and (p.name == "current.json" or (p.name.startswith("batch-") and p.name.endswith(".json")))
    )
    scratch_dirs = sorted(
        p for p in src_repo_dir.iterdir()
        if p.is_dir() and p.name.startswith("scratch-")
    )

    converted: list[tuple[Path, bytes, dict[str, Any]]] = []
    for jf in json_files:
        raw = jf.read_bytes()
        # Archived batch-*.json files are always closed; current.json obeys allow_active.
        file_allow_active = allow_active if jf.name == "current.json" else False
        out_bytes, info = convert_state_document(raw, allow_active=file_allow_active)
        info["file"] = jf.name
        converted.append((jf, out_bytes, info))

    if apply:
        if dst_repo_dir.exists() and force:
            shutil.rmtree(dst_repo_dir)
        dst_repo_dir.mkdir(parents=True, exist_ok=True)
        for jf, out_bytes, _ in converted:
            tmp = dst_repo_dir / f".{jf.name}.tmp"
            tmp.write_bytes(out_bytes)
            tmp.replace(dst_repo_dir / jf.name)
        for sd in scratch_dirs:
            shutil.copytree(sd, dst_repo_dir / sd.name)

    return {
        "repo_key": src_repo_dir.name,
        "source": str(src_repo_dir),
        "dest": str(dst_repo_dir),
        "applied": apply,
        "files": [info for _, _, info in converted],
        "scratch_dirs": [sd.name for sd in scratch_dirs],
    }


def default_root(leaf: str) -> Path:
    return Path(tempfile.gettempdir()) / "ModelRelay" / leaf


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Convert legacy ModelRelay agent-v3 batch stores (schema v3-alpha) to batches (schema 1)."
    )
    parser.add_argument(
        "--source",
        type=Path,
        default=default_root("agent-v3"),
        help="Source legacy store root (default: %%TEMP%%\\ModelRelay\\agent-v3)",
    )
    parser.add_argument(
        "--dest",
        type=Path,
        default=default_root("batches"),
        help="Destination schema-1 store root (default: %%TEMP%%\\ModelRelay\\batches)",
    )
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument(
        "--project",
        type=Path,
        help="Migrate only the store for this Git repository (e.g. <local-drive>\\Repos\\pilot-project)",
    )
    group.add_argument(
        "--repo-key",
        help="Migrate a single 40-hex repository key directory directly",
    )
    group.add_argument(
        "--all",
        action="store_true",
        help="Migrate every repository directory under --source",
    )
    parser.add_argument(
        "--apply",
        action="store_true",
        help="Write migrated files to --dest (default is dry-run preview)",
    )
    parser.add_argument(
        "--force",
        action="store_true",
        help="Replace an existing destination repository store when --apply is set",
    )
    parser.add_argument(
        "--allow-active",
        action="store_true",
        help="Permit migrating an unclosed active batch (default refuses active batches)",
    )
    parser.add_argument("--json", action="store_true", help="Emit JSON summary")

    args = parser.parse_args(argv)
    source_root: Path = args.source
    dest_root: Path = args.dest

    if args.project is not None:
        main_repo = resolve_git_main_repo(args.project)
        keys = [canonical_repo_key(main_repo)]
    elif args.repo_key is not None:
        keys = [args.repo_key]
    else:
        if not source_root.is_dir():
            print(f"error: source root does not exist: {source_root}", file=sys.stderr)
            return 1
        keys = sorted(p.name for p in source_root.iterdir() if p.is_dir())

    reports = []
    try:
        for key in keys:
            reports.append(
                migrate_repo_dir(
                    source_root / key,
                    dest_root / key,
                    apply=args.apply,
                    force=args.force,
                    allow_active=args.allow_active,
                )
            )
    except Exception as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1

    if args.json:
        print(json.dumps({"mode": "apply" if args.apply else "dry-run", "stores": reports}, indent=2))
    else:
        mode = "APPLIED" if args.apply else "DRY-RUN (pass --apply to write)"
        print(f"ModelRelay batch store migration [{mode}]")
        for rep in reports:
            print(f"  {rep['repo_key']}: {len(rep['files'])} batch file(s), {len(rep['scratch_dirs'])} scratch dir(s)")
            print(f"    source: {rep['source']}")
            print(f"    dest:   {rep['dest']}")
            for f in rep["files"]:
                print(
                    f"    - {f['file']} (batch={f['batch']}, closed={f['closed']}, "
                    f"schema {f['old_schema']} -> {f['new_schema']}, v31_stripped={f['v31_stripped']})"
                )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

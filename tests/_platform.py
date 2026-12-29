"""Shared cross-platform path, manifest, and environment helpers for ModelRelay test suites."""
from __future__ import annotations

import json
import re
import shutil
import sys
from pathlib import Path
from typing import Dict, Optional

REPO_ROOT = Path(__file__).resolve().parent.parent
IS_WINDOWS = sys.platform == "win32"
EXE_SUFFIX = ".exe" if IS_WINDOWS else ""


def workspace_version() -> str:
    """Read the current `[workspace.package].version` from `Cargo.toml`."""
    raw = (REPO_ROOT / "Cargo.toml").read_text(encoding="utf-8")
    m = re.search(r'(?m)^version\s*=\s*"([^"]+)"', raw)
    if not m:
        raise RuntimeError("Missing workspace version in Cargo.toml")
    return m.group(1)


def exe_name(stem: str) -> str:
    """Return the platform executable filename for `stem` (appends `.exe` on Windows)."""
    if stem.endswith(".exe"):
        stem = stem[:-4]
    return f"{stem}{EXE_SUFFIX}"


def _cwd_or_repo(rel: Path) -> Path:
    """Prefer `cwd`-relative build artifacts (required by `isolated_controls.py`
    disposable workspaces), falling back to `REPO_ROOT` if invoked elsewhere."""
    return rel if rel.exists() else REPO_ROOT / rel


def cli_bin(profile: str = "debug") -> Path:
    return _cwd_or_repo(Path("target") / profile / exe_name("modelrelay"))


def tray_bin(profile: str = "debug") -> Path:
    return _cwd_or_repo(Path("target") / profile / exe_name("modelrelay-tray"))


def plugin_bin(
    build_dir: str,
    stem: str,
    *,
    profile: str = "debug",
    example: bool = False,
) -> Path:
    base = Path(build_dir) / profile
    if example:
        base = base / "examples"
    return _cwd_or_repo(base / exe_name(stem))


def stage_manifest(
    src: Path,
    dst: Path,
    *,
    executable_stem: Optional[str] = None,
) -> Path:
    """Copy a plugin manifest JSON to `dst`, normalizing `"executable"` on non-Windows.

    On Windows with no `executable_stem` override, preserves the source bytes verbatim so
    checked-in manifests keep identical SHA-256 digests. On non-Windows (or when overriding
    the stem), rewrites `"executable"` to the platform executable filename.
    """
    dst.parent.mkdir(parents=True, exist_ok=True)
    if IS_WINDOWS and executable_stem is None:
        shutil.copyfile(src, dst)
        return dst
    data = json.loads(src.read_text(encoding="utf-8"))
    if executable_stem is not None:
        data["executable"] = exe_name(executable_stem)
    elif isinstance(data.get("executable"), str):
        data["executable"] = exe_name(data["executable"])
    dst.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
    return dst


def diagnostics_env(root: Path) -> Dict[str, str]:
    """Environment overrides routing `modelrelay-core` diagnostics storage under `root`."""
    resolved = root.resolve()
    if IS_WINDOWS:
        # On Windows, keep testing the default %LOCALAPPDATA%\ModelRelay\diagnostics-v1 path.
        return {"LOCALAPPDATA": str(resolved)}
    return {"MODELRELAY_DIAGNOSTICS_DIR": str(resolved / "ModelRelay" / "diagnostics-v1")}

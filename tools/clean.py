#!/usr/bin/env python3
"""Inspect or clean ModelRelay Cargo build caches safely.

Operates strictly on known Cargo target directories (`target/`, plugin build
caches under `local/*-build` / `local/lmstudio-plugin`, and stray duplicate
`plugins/*/target/` directories). Never modifies `local/operator/`, backups,
archives, or tracked source files.

Examples:
    python -B tools/clean.py                         # read-only disk usage report
    python -B tools/clean.py --sweep --days 14       # prune stale artifacts via cargo-sweep
    python -B tools/clean.py --sweep --installed     # prune artifacts from old rustc toolchains
    python -B tools/clean.py --debug                 # drop debug caches, keep release binaries
    python -B tools/clean.py --duplicates            # drop stray plugins/*/target duplicates
    python -B tools/clean.py --all --dry-run         # preview full build-cache reset
"""
from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path
from typing import Dict, List, Sequence, Tuple

REPO_ROOT = Path(__file__).resolve().parent.parent

# Canonical (manifest_rel, target_dir_rel) pairs matching tools/test.py and CI.
CANONICAL_CACHES: Tuple[Tuple[str, str], ...] = (
    ("Cargo.toml", "target"),
    ("plugins/lmstudio-backend/Cargo.toml", "local/lmstudio-plugin"),
    ("plugins/opencode-provider/Cargo.toml", "local/opencode-provider-build"),
    ("plugins/t3-code/Cargo.toml", "local/t3-code-build"),
    ("tests/fixtures/mock-backend/Cargo.toml", "local/mock-build"),
)

# Stray duplicate target dirs created when Cargo is invoked directly inside a plugin
# folder without `--target-dir local/...`.
DUPLICATE_PLUGIN_TARGETS: Tuple[Tuple[str, str], ...] = (
    ("plugins/lmstudio-backend/Cargo.toml", "plugins/lmstudio-backend/target"),
    ("plugins/opencode-provider/Cargo.toml", "plugins/opencode-provider/target"),
    ("plugins/t3-code/Cargo.toml", "plugins/t3-code/target"),
    ("tests/fixtures/mock-backend/Cargo.toml", "tests/fixtures/mock-backend/target"),
)


def fmt_bytes(num_bytes: int) -> str:
    value = float(num_bytes)
    for unit in ("B", "KiB", "MiB", "GiB", "TiB"):
        if value < 1024.0 or unit == "TiB":
            return f"{value:6.2f} {unit}"
        value /= 1024.0
    return f"{value:6.2f} TiB"


def dir_size_bytes(path: Path) -> Tuple[int, int]:
    """Return `(total_bytes, file_count)` without following symlinks."""
    if not path.exists() or path.is_symlink():
        return 0, 0
    if path.is_file():
        try:
            return path.stat(follow_symlinks=False).st_size, 1
        except OSError:
            return 0, 0
    total = 0
    files = 0
    stack = [path]
    while stack:
        cur = stack.pop()
        try:
            with os.scandir(cur) as it:
                for entry in it:
                    try:
                        if entry.is_symlink():
                            continue
                        if entry.is_dir(follow_symlinks=False):
                            stack.append(Path(entry.path))
                        else:
                            total += entry.stat(follow_symlinks=False).st_size
                            files += 1
                    except OSError:
                        pass
        except OSError:
            pass
    return total, files


def all_cache_pairs() -> Tuple[Tuple[str, str], ...]:
    return CANONICAL_CACHES + DUPLICATE_PLUGIN_TARGETS


def measure_caches(repo_root: Path = REPO_ROOT) -> List[Tuple[str, int, int]]:
    rows: List[Tuple[str, int, int]] = []
    for _, rel in all_cache_pairs():
        full = repo_root / rel
        if full.exists():
            sz, fc = dir_size_bytes(full)
            rows.append((rel, sz, fc))
    return rows


def remove_tree_safe(path: Path, *, repo_root: Path, dry_run: bool) -> Tuple[int, int]:
    """Delete a known cache directory after refusing symlinks and out-of-repo paths."""
    if not path.exists():
        return 0, 0
    if path.is_symlink():
        raise SystemExit(f"Refusing to delete symlinked cache path: {path}")
    resolved_root = repo_root.resolve()
    resolved_path = path.resolve()
    try:
        resolved_path.relative_to(resolved_root)
    except ValueError as exc:
        raise SystemExit(
            f"Refusing to delete path outside repository root: {resolved_path}"
        ) from exc

    sz, fc = dir_size_bytes(path)
    rel = path.relative_to(repo_root).as_posix()
    if dry_run:
        print(f"[dry-run] would remove {rel} ({fmt_bytes(sz)}, {fc} files)")
        return sz, fc

    shutil.rmtree(path)
    print(f"Removed {rel} ({fmt_bytes(sz)}, {fc} files)")
    return sz, fc


def print_report(repo_root: Path = REPO_ROOT) -> int:
    rows = measure_caches(repo_root)
    if not rows:
        print("Cargo build caches: 0.00 B (none present)")
        return 0
    total_sz = sum(sz for _, sz, _ in rows)
    total_fc = sum(fc for _, _, fc in rows)
    print(f"Cargo build caches total: {fmt_bytes(total_sz).strip()} ({total_fc} files)")
    for rel, sz, fc in sorted(rows, key=lambda r: r[1], reverse=True):
        print(f"  {fmt_bytes(sz)}  ({fc:>7} files)  {rel}")
    return 0


def run_sweep(
    *,
    repo_root: Path,
    days: int | None,
    installed: bool,
    dry_run: bool,
    sweep_exe: str | None = None,
    runner=subprocess.run,
) -> int:
    exe = sweep_exe if sweep_exe is not None else shutil.which("cargo-sweep")
    if not exe:
        print(
            "cargo-sweep is not installed.\n"
            "Install it with:\n"
            "  cargo install cargo-sweep\n"
            "Or reclaim space immediately without extra tools:\n"
            "  python -B tools/clean.py --debug      # drop debug caches, keep release builds\n"
            "  python -B tools/clean.py --all        # full build-cache reset",
            file=sys.stderr,
        )
        return 1

    # cargo-sweep's CLI makes `--installed` and `--time <DAYS>` mutually exclusive,
    # so run them as separate passes when both are requested.
    passes: List[List[str]] = []
    if installed:
        passes.append(["--installed"])
    if days is not None:
        if days < 0:
            raise SystemExit("--days must be >= 0")
        passes.append(["--time", str(days)])
    if not passes:
        passes.append(["--time", "14"])
    if dry_run:
        passes = [[*p, "--dry-run"] for p in passes]

    ran = 0
    for manifest_rel, target_rel in all_cache_pairs():
        target_path = repo_root / target_rel
        if not target_path.exists():
            continue
        if target_path.is_symlink():
            raise SystemExit(f"Refusing to sweep symlinked cache path: {target_path}")
        manifest_dir = (repo_root / manifest_rel).parent
        env: Dict[str, str] = dict(os.environ)
        env["CARGO_TARGET_DIR"] = str(target_path.resolve())
        print(f"=== sweeping {target_rel} ({manifest_rel}) ===", flush=True)
        for sweep_flags in passes:
            cmd = [exe, "sweep", *sweep_flags]
            proc = runner(cmd, cwd=manifest_dir, env=env, check=False)
            if proc.returncode != 0:
                raise SystemExit(
                    f"cargo-sweep failed on {target_rel} (exit {proc.returncode})"
                )
        ran += 1

    if ran == 0:
        print("No Cargo build cache directories exist; nothing to sweep.")
    return 0


def main(argv: Sequence[str] | None = None, *, repo_root: Path = REPO_ROOT) -> int:
    parser = argparse.ArgumentParser(
        description="Inspect or clean ModelRelay Cargo build caches without touching local/operator/."
    )
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--sweep",
        action="store_true",
        help="Prune stale artifacts across all Cargo target dirs using cargo-sweep",
    )
    mode.add_argument(
        "--debug",
        action="store_true",
        help="Remove debug build artifacts while preserving release binaries",
    )
    mode.add_argument(
        "--duplicates",
        action="store_true",
        help="Remove stray plugins/*/target duplicate target directories",
    )
    mode.add_argument(
        "--all",
        action="store_true",
        help="Remove all known Cargo build-cache directories (preserves local/operator/ and backups)",
    )
    parser.add_argument(
        "--days",
        type=int,
        default=None,
        help="Age threshold in days for --sweep (default: 14 unless --installed is set)",
    )
    parser.add_argument(
        "--installed",
        action="store_true",
        help="With --sweep, also prune artifacts from uninstalled rustc toolchains",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Preview removals or sweep actions without deleting files",
    )
    args = parser.parse_args(argv)

    if args.sweep:
        days = args.days
        if days is None and not args.installed:
            days = 14
        return run_sweep(
            repo_root=repo_root,
            days=days,
            installed=args.installed,
            dry_run=args.dry_run,
        )

    if args.debug:
        reclaimed = 0
        files = 0
        for _, rel in all_cache_pairs():
            sz, fc = remove_tree_safe(
                repo_root / rel / "debug", repo_root=repo_root, dry_run=args.dry_run
            )
            reclaimed += sz
            files += fc
        label = "Would reclaim" if args.dry_run else "Reclaimed"
        print(f"{label} {fmt_bytes(reclaimed).strip()} ({files} files) from debug caches.")
        return 0

    if args.duplicates:
        reclaimed = 0
        files = 0
        for _, rel in DUPLICATE_PLUGIN_TARGETS:
            sz, fc = remove_tree_safe(
                repo_root / rel, repo_root=repo_root, dry_run=args.dry_run
            )
            reclaimed += sz
            files += fc
        label = "Would reclaim" if args.dry_run else "Reclaimed"
        print(
            f"{label} {fmt_bytes(reclaimed).strip()} ({files} files) from duplicate plugin target dirs."
        )
        return 0

    if args.all:
        reclaimed = 0
        files = 0
        for _, rel in all_cache_pairs():
            sz, fc = remove_tree_safe(
                repo_root / rel, repo_root=repo_root, dry_run=args.dry_run
            )
            reclaimed += sz
            files += fc
        label = "Would reclaim" if args.dry_run else "Reclaimed"
        print(f"{label} {fmt_bytes(reclaimed).strip()} ({files} files) across all Cargo build caches.")
        return 0

    return print_report(repo_root)


if __name__ == "__main__":
    sys.exit(main())

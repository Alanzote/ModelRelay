#!/usr/bin/env python3
"""Unified cross-platform offline test runner for ModelRelay.

Default mode runs Rust formatting, strict Clippy (-D warnings), Rust tests,
offline builds across the workspace and all 4 standalone plugin/fixture
manifests, the zero-GUI CLI dependency check, version consistency verification,
Windows PE resource checks (on Windows), and every deterministic suite in
tests/offline/.

Optional switches enable additional test tiers:
  --desktop     Run isolated-control Windows desktop suites (Windows job-free desktop)
  --tray        Include interactive Windows tray acceptance (implies --desktop)
  --lifetime    Include Windows job breakaway lifetime suite (implies --desktop)
  --opencode    Run opt-in OpenCode binary suites in tests/opencode/
  --skip-build  Skip Cargo fmt/clippy/test/build steps when iterating on Python tests
  --offline     Pass --offline to Cargo commands (for air-gapped or pre-warmed caches)
  --headless    Skip live OpenGL/Explorer tray integration harnesses (for headless CI VMs)
  --jobs N      Max concurrent offline Python test suites (default: min(4, CPU count))
"""
from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor, as_completed
import os
import re
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path
from typing import List, Sequence, Tuple

REPO_ROOT = Path(__file__).resolve().parent.parent
IS_WINDOWS = sys.platform == "win32"

# Standalone plugin/fixture manifests run before the main workspace so `modelrelay-ops`
# integration tests reuse already-built plugin binaries instead of recompiling them.
CARGO_SUITES: Tuple[Tuple[str, str], ...] = (
    ("tests/fixtures/mock-backend/Cargo.toml", "local/mock-build"),
    ("plugins/lmstudio-backend/Cargo.toml", "local/lmstudio-plugin"),
    ("plugins/opencode-provider/Cargo.toml", "local/opencode-provider-build"),
    ("plugins/t3-code/Cargo.toml", "local/t3-code-build"),
    ("Cargo.toml", "target"),
)

# Parallel-safe offline suites (isolated temp dirs, ephemeral loopback ports, no global pipe scans).
# Ordered longest-first (LPT) so parallel workers minimize tail latency.
PARALLEL_OFFLINE_SUITES: Tuple[str, ...] = (
    "tests/offline/worktree_acceptance.py",
    "tests/offline/provider_and_mcp_acceptance.py",
    "tests/offline/mcp_contract.py",
    "tests/offline/skills_cli.py",
    "tests/offline/simulation.py",
    "tests/offline/native_inspection.py",
    "tests/offline/supervised.py",
    "tests/offline/native_routing.py",
    "tests/offline/cold_catalog.py",
    "tests/offline/migrate_agent_v3_store_test.py",
    "tests/offline/version_changelog_test.py",
    "tests/offline/clean_tool_test.py",
    "tests/offline/diagnostics.py",
    "tests/offline/autostart_cli.py",
    "tests/offline/http_cancel.py",
)

# Suites whose preflight/apply inspects the global ModelRelay control named-pipe namespace
# and therefore must not overlap with simulated-relay suites.
EXCLUSIVE_OFFLINE_SUITES: Tuple[str, ...] = (
    "tests/offline/presets_cli.py",
    "tests/offline/benchmark_cli.py",
    "tests/offline/update_cli.py",
)

FORBIDDEN_CLI_CRATES: Tuple[str, ...] = (
    "egui",
    "eframe",
    "winit",
    "glow",
    "rfd",
    "modelrelay-tray",
    "modelrelay-ui",
)


def run_cmd(
    cmd: Sequence[str], *, capture: bool = False, env: dict[str, str] | None = None
) -> subprocess.CompletedProcess:
    proc = subprocess.run(
        list(cmd),
        cwd=REPO_ROOT,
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


def invoke_cargo(args: Sequence[str]) -> None:
    env: dict[str, str] | None = None
    if args and args[0] != "fmt":
        # Avoid generating gigabytes of incremental compilation caches during
        # full-suite runs while still honoring an explicit caller override.
        env = dict(os.environ)
        env.setdefault("CARGO_INCREMENTAL", "0")
    run_cmd(["cargo", *args], env=env)


def maybe_sweep_build_caches(
    *,
    repo_root: Path = REPO_ROOT,
    threshold_gib: float | None = None,
    env: dict[str, str] | None = None,
    sweep_exe: str | None = None,
    runner=subprocess.run,
) -> bool:
    """Check total Cargo build-cache size; auto-sweep stale artifacts locally when oversized.

    Returns True if an auto-sweep was invoked, False otherwise. Never fails a passing
    test run on transient lock errors or missing optional tools.
    """
    proc_env = os.environ if env is None else env
    if threshold_gib is None:
        raw_thresh = proc_env.get("MODELRELAY_CACHE_WARN_GIB", "12")
        try:
            threshold_gib = max(0.0, float(raw_thresh))
        except ValueError:
            threshold_gib = 12.0

    cache_dirs = (
        "target",
        "local/lmstudio-plugin",
        "local/opencode-provider-build",
        "local/t3-code-build",
        "local/mock-build",
        "plugins/lmstudio-backend/target",
        "plugins/opencode-provider/target",
        "plugins/t3-code/target",
        "tests/fixtures/mock-backend/target",
    )
    total = 0
    for rel in cache_dirs:
        root = repo_root / rel
        if not root.exists() or root.is_symlink():
            continue
        stack = [root]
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
                        except OSError:
                            pass
            except OSError:
                pass
    gib = total / (1024 ** 3)
    if gib < threshold_gib:
        return False

    in_ci = bool(proc_env.get("CI"))
    auto_disabled = proc_env.get("MODELRELAY_AUTO_SWEEP") == "0"
    exe = sweep_exe if sweep_exe is not None else shutil.which("cargo-sweep")

    if in_ci or auto_disabled or not exe:
        hint = (
            "run 'python -B tools/clean.py --sweep' (or '--debug' / '--all') to reclaim space"
            if exe
            else "install cargo-sweep (`cargo install cargo-sweep`) for auto-sweep, "
            "or run 'python -B tools/clean.py --debug' / '--all'"
        )
        print(
            f"=== [disk] Cargo build caches are {gib:.1f} GiB — {hint} ===",
            flush=True,
        )
        return False

    print(
        f"=== [disk] Cargo build caches are {gib:.1f} GiB (>= {threshold_gib:.1f} GiB); "
        "auto-sweeping stale artifacts via cargo-sweep ===",
        flush=True,
    )
    proc = runner(
        [sys.executable, "-B", "tools/clean.py", "--sweep", "--days", "14", "--installed"],
        cwd=repo_root,
        check=False,
    )
    if proc.returncode != 0:
        print(
            f"=== [disk] auto-sweep exited {proc.returncode}; "
            "run 'python -B tools/clean.py --sweep' manually if needed ===",
            flush=True,
        )
    return True


def invoke_python_suite(script: str, extra_args: Sequence[str] = ()) -> None:
    print(f"=== {script} ===", flush=True)
    run_cmd([sys.executable, "-B", script, *extra_args])


def invoke_offline_suites(suites: Sequence[str], jobs: int) -> None:
    if jobs <= 1 or len(suites) <= 1:
        for suite in suites:
            invoke_python_suite(suite)
        return

    print(f"=== Running {len(suites)} offline Python suites ({jobs} workers) ===", flush=True)
    print_lock = threading.Lock()
    failures: List[Tuple[str, int, str, str]] = []

    def _run_one(suite: str) -> Tuple[str, int, float, str, str]:
        started = time.monotonic()
        proc = subprocess.run(
            [sys.executable, "-B", suite],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            check=False,
        )
        return suite, proc.returncode, time.monotonic() - started, proc.stdout, proc.stderr

    with ThreadPoolExecutor(max_workers=jobs) as pool:
        future_map = {pool.submit(_run_one, s): s for s in suites}
        for fut in as_completed(future_map):
            suite, rc, elapsed, out, err = fut.result()
            with print_lock:
                status = "OK" if rc == 0 else f"FAILED (exit {rc})"
                print(f"=== {suite} [{status}, {elapsed:.1f}s] ===", flush=True)
                if rc != 0:
                    if out:
                        print(out, end="")
                    if err:
                        print(err, end="", file=sys.stderr)
                    failures.append((suite, rc, out, err))

    if failures:
        names = ", ".join(s for s, _, _, _ in failures)
        raise SystemExit(f"Offline Python suite(s) failed: {names}")


def run_windows_resources() -> None:
    if not IS_WINDOWS:
        print("=== [skip] tests/offline/windows_resources.ps1 (Windows-only PE resource check) ===", flush=True)
        return
    print("=== tests/offline/windows_resources.ps1 ===", flush=True)
    shell = shutil.which("powershell") or shutil.which("pwsh")
    if not shell:
        raise SystemExit("Neither powershell nor pwsh found to run tests/offline/windows_resources.ps1")
    # Clear inherited PSModulePath when invoking Windows PowerShell 5.1 from a pwsh 7 parent (e.g. GitHub Actions).
    env = {k: v for k, v in os.environ.items() if k.lower() != "psmodulepath"}
    run_cmd([shell, "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "tests/offline/windows_resources.ps1"], env=env)


def main(argv: List[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Unified cross-platform offline test runner for ModelRelay.")
    parser.add_argument("--desktop", action="store_true", help="Run isolated-control desktop suites (Windows)")
    parser.add_argument("--tray", action="store_true", help="Include interactive Windows tray acceptance (implies --desktop)")
    parser.add_argument("--lifetime", action="store_true", help="Include Windows job breakaway lifetime suite (implies --desktop)")
    parser.add_argument("--opencode", action="store_true", help="Run opt-in OpenCode binary suites in tests/opencode/")
    parser.add_argument("--skip-build", action="store_true", help="Skip Cargo fmt/check/clippy/test/build steps")
    parser.add_argument("--offline", action="store_true", help="Pass --offline to Cargo commands (requires pre-warmed cache)")
    parser.add_argument(
        "--headless",
        action="store_true",
        help="Skip live OpenGL/Win32 tray harnesses (tray_harness, tray_win32_e2e) that require a desktop GPU and Explorer",
    )
    default_jobs = min(4, max(1, os.cpu_count() or 1))
    parser.add_argument(
        "--jobs",
        type=int,
        default=default_jobs,
        help=f"Max concurrent offline Python suites (default: {default_jobs}; pass 1 for sequential)",
    )
    args = parser.parse_args(argv)

    desktop = args.desktop or args.tray or args.lifetime
    offline_flag: List[str] = ["--offline"] if args.offline else []

    if not args.skip_build:
        for manifest, target_dir in CARGO_SUITES:
            fmt_args = ["fmt", "--manifest-path", manifest]
            if manifest == "Cargo.toml":
                fmt_args.append("--all")
            fmt_args.extend(["--", "--check"])
            invoke_cargo(fmt_args)

            common = ["--locked", *offline_flag, "--manifest-path", manifest, "--target-dir", target_dir]
            if manifest == "Cargo.toml":
                common.append("--workspace")
            # `cargo clippy --all-targets` is a strict superset of `cargo check --all-targets`.
            invoke_cargo(["clippy", *common, "--all-targets", "--", "-D", "warnings"])
            if manifest == "Cargo.toml" and args.headless:
                print(
                    "=== [skip] modelrelay-tray live OpenGL/Win32 harnesses "
                    "(tray_harness, tray_win32_e2e) — requires desktop GPU + Explorer (--headless) ===",
                    flush=True,
                )
                invoke_cargo([
                    "test", *common, "--",
                    "--skip", "automated_live_winit_opengl_tray_harness",
                    "--skip", "automated_real_windows_tray_win32_e2e_harness",
                ])
            else:
                invoke_cargo(["test", *common])

            if manifest == "Cargo.toml":
                invoke_cargo([
                    "build", *offline_flag, "--locked", "--workspace",
                    "--bins", "--example", "release_sign",
                    "--target-dir", target_dir,
                ])
            elif manifest == "plugins/lmstudio-backend/Cargo.toml":
                invoke_cargo([
                    "build", *offline_flag, "--locked",
                    "--manifest-path", manifest,
                    "--target-dir", target_dir,
                    "--bins", "--example", "lmstudio-fixture",
                ])
            else:
                invoke_cargo([
                    "build", *offline_flag, "--locked",
                    "--manifest-path", manifest,
                    "--target-dir", target_dir,
                ])

    print("=== verify modelrelay-cli links zero GUI/tray crates ===", flush=True)
    tree = run_cmd(["cargo", "tree", "-p", "modelrelay-cli", *offline_flag], capture=True).stdout
    for forbidden in FORBIDDEN_CLI_CRATES:
        if re.search(rf"\b{re.escape(forbidden)}\b", tree):
            raise SystemExit(f"modelrelay-cli unexpectedly depends on GUI/tray crate: {forbidden}")

    print("=== tools/version.py check ===", flush=True)
    run_cmd([sys.executable, "-B", "tools/version.py", "check"])

    run_windows_resources()

    invoke_offline_suites(PARALLEL_OFFLINE_SUITES, max(1, args.jobs))
    for suite in EXCLUSIVE_OFFLINE_SUITES:
        invoke_python_suite(suite)

    if args.opencode:
        invoke_python_suite("tests/opencode/opencode_compat.py")
        invoke_python_suite("tests/opencode/opencode_roles.py")

    if desktop:
        if not IS_WINDOWS:
            raise SystemExit("Desktop/tray/lifetime suites currently require Windows (Win32 control pipes & tray host).")
        iso_args: List[str] = []
        if args.lifetime:
            iso_args.append("--lifetime")
        if args.tray:
            iso_args.append("--tray")
        invoke_python_suite("tests/desktop/isolated_controls.py", iso_args)
        invoke_python_suite("tests/desktop/operator_deadlines.py")
        invoke_python_suite("tests/desktop/concurrency.py")

    maybe_sweep_build_caches()
    return 0


if __name__ == "__main__":
    sys.exit(main())

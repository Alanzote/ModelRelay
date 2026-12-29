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
  --skip-build  Skip Cargo fmt/check/clippy/test/build steps when iterating on Python tests
  --offline     Pass --offline to Cargo commands (for air-gapped or pre-warmed caches)
  --headless    Skip live OpenGL/Explorer tray integration harnesses (for headless CI VMs)
"""
from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path
from typing import List, Sequence, Tuple

REPO_ROOT = Path(__file__).resolve().parent.parent
IS_WINDOWS = sys.platform == "win32"

CARGO_SUITES: Tuple[Tuple[str, str], ...] = (
    ("Cargo.toml", "target"),
    ("tests/fixtures/mock-backend/Cargo.toml", "local/mock-build"),
    ("plugins/lmstudio-backend/Cargo.toml", "local/lmstudio-plugin"),
    ("plugins/opencode-provider/Cargo.toml", "local/opencode-provider-build"),
    ("plugins/t3-code/Cargo.toml", "local/t3-code-build"),
)

OFFLINE_SUITES: Tuple[str, ...] = (
    "tests/offline/simulation.py",
    "tests/offline/native_inspection.py",
    "tests/offline/native_routing.py",
    "tests/offline/supervised.py",
    "tests/offline/http_cancel.py",
    "tests/offline/cold_catalog.py",
    "tests/offline/diagnostics.py",
    "tests/offline/skills_cli.py",
    "tests/offline/autostart_cli.py",
    "tests/offline/update_cli.py",
    "tests/offline/mcp_contract.py",
    "tests/offline/provider_and_mcp_acceptance.py",
    "tests/offline/worktree_acceptance.py",
    "tests/offline/benchmark_cli.py",
    "tests/offline/migrate_agent_v3_store_test.py",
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
    run_cmd(["cargo", *args])


def invoke_python_suite(script: str, extra_args: Sequence[str] = ()) -> None:
    print(f"=== {script} ===", flush=True)
    run_cmd([sys.executable, "-B", script, *extra_args])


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
            invoke_cargo(["check", *common, "--all-targets"])
            invoke_cargo(["clippy", *common, "--all-targets", "--", "-D", "warnings"])
            if manifest == "Cargo.toml" and args.headless:
                invoke_cargo(["test", *common, "--exclude", "modelrelay-tray"])
                invoke_cargo([
                    "test", "--locked", *offline_flag,
                    "--manifest-path", manifest, "--target-dir", target_dir,
                    "-p", "modelrelay-tray", "--lib",
                ])
                print(
                    "=== [skip] modelrelay-tray live OpenGL/Win32 harnesses "
                    "(tray_harness, tray_win32_e2e) — requires desktop GPU + Explorer (--headless) ===",
                    flush=True,
                )
            else:
                invoke_cargo(["test", *common])

        invoke_cargo(["build", *offline_flag, "--locked", "--workspace", "--target-dir", "target"])
        invoke_cargo([
            "build", *offline_flag, "--locked",
            "-p", "modelrelay-ops", "--example", "release_sign",
            "--target-dir", "target",
        ])
        invoke_cargo([
            "build", *offline_flag, "--locked",
            "--manifest-path", "tests/fixtures/mock-backend/Cargo.toml",
            "--target-dir", "local/mock-build",
        ])
        invoke_cargo([
            "build", *offline_flag, "--locked",
            "--manifest-path", "plugins/lmstudio-backend/Cargo.toml",
            "--target-dir", "local/lmstudio-plugin",
            "--bins", "--example", "lmstudio-fixture",
        ])
        invoke_cargo([
            "build", *offline_flag, "--locked",
            "--manifest-path", "plugins/opencode-provider/Cargo.toml",
            "--target-dir", "local/opencode-provider-build",
        ])
        invoke_cargo([
            "build", *offline_flag, "--locked",
            "--manifest-path", "plugins/t3-code/Cargo.toml",
            "--target-dir", "local/t3-code-build",
        ])

    print("=== verify modelrelay-cli links zero GUI/tray crates ===", flush=True)
    tree = run_cmd(["cargo", "tree", "-p", "modelrelay-cli", *offline_flag], capture=True).stdout
    for forbidden in FORBIDDEN_CLI_CRATES:
        if re.search(rf"\b{re.escape(forbidden)}\b", tree):
            raise SystemExit(f"modelrelay-cli unexpectedly depends on GUI/tray crate: {forbidden}")

    print("=== tools/version.py check ===", flush=True)
    run_cmd([sys.executable, "-B", "tools/version.py", "check"])

    run_windows_resources()

    for suite in OFFLINE_SUITES:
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

    return 0


if __name__ == "__main__":
    sys.exit(main())

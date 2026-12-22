"""Run Windows operator tests without enumerating production control pipes."""
import argparse
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import uuid


def copy_operator_sources(root):
    """Keep disposable builds on the same Windows packaging path as the CLI."""
    for name in ("Cargo.toml", "Cargo.lock", "build.rs"):
        shutil.copyfile(name, root / name)
    for name in ("src", "resources/windows", "integrations/agent",
                 "contracts/monitor", "contracts/skills", "plugins/windows-monitor", "roles"):
        shutil.copytree(name, root / name)


def isolate_control(root):
    # Keep path, account and generation checks intact. A separate namespace
    # also covers CLI subprocesses launched from the private console tests.
    control = root / "src/control.rs"
    source = control.read_bytes()
    prefix = b"ModelRelay-v1-"
    if source.count(prefix) != 1:
        raise RuntimeError("Cannot isolate control discovery")
    isolated = b"ModelRelay-test-" + uuid.uuid4().hex.encode() + b"-"
    control.write_bytes(source.replace(prefix, isolated))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tray", action="store_true",
                        help="Also show native tray menus on the interactive test desktop")
    parser.add_argument("--lifetime", action="store_true",
                        help="Check operator and tray survival after closing a disposable job")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(dir="local") as temp:
        root = Path(temp).resolve()
        copy_operator_sources(root)
        for name in ("plugins/lmstudio-backend/live.json",
                     "local/lmstudio-plugin/debug/examples/native-live.exe",
                     "local/mock-build/debug/mock-backend.exe",
                     "fixtures/mock-backend/plugin.json", "fixtures/mock-backend/relay.example.json"):
            dest = root / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(name, dest)
        fixtures = "plugins/lmstudio-backend/fixtures"
        shutil.copytree(fixtures, root / fixtures)
        isolate_control(root)
        subprocess.run(["cargo", "build", "--locked", "--offline", "--target-dir", "target"],
                       check=True, cwd=root, timeout=240)
        tests_root = Path(__file__).resolve().parents[1]
        suites = [
            tests_root / "offline/diagnostics.py",
            tests_root / "desktop/operator_cli.py",
            tests_root / "desktop/live_cli.py",
            tests_root / "desktop/desktop_windows.py",
        ]
        if args.lifetime:
            suites.insert(0, tests_root / "desktop/launcher_lifetime.py")
        if args.tray:
            suites.append(tests_root / "desktop/tray_windows.py")
        for suite in suites:
            subprocess.run([sys.executable, "-B", suite],
                           cwd=root, check=True, timeout=200)


if __name__ == "__main__":
    main()

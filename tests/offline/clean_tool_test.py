#!/usr/bin/env python3
"""Offline unit tests for tools/clean.py safe build-cache cleanup."""
from __future__ import annotations

import importlib.util
import io
import subprocess
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent.parent


def load_module(name: str, rel_path: str):
    spec = importlib.util.spec_from_file_location(name, REPO_ROOT / rel_path)
    assert spec and spec.loader
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


CLEAN = load_module("modelrelay_clean", "tools/clean.py")
TEST_RUNNER = load_module("modelrelay_test_runner", "tools/test.py")


def seed_fake_repo(root: Path) -> None:
    files = {
        "target/debug/modelrelay.pdb": b"d" * 2048,
        "target/release/modelrelay.exe": b"r" * 1024,
        "local/lmstudio-plugin/debug/lmstudio.pdb": b"l" * 1024,
        "local/lmstudio-plugin/release/lmstudio-backend.exe": b"b" * 512,
        "local/opencode-provider-build/debug/opencode.pdb": b"o" * 256,
        "local/t3-code-build/debug/t3.pdb": b"t" * 256,
        "local/mock-build/debug/mock.pdb": b"m" * 256,
        "plugins/lmstudio-backend/target/debug/dup.pdb": b"x" * 1024,
        "plugins/t3-code/target/debug/dup2.pdb": b"y" * 512,
        # Protected operator & backup paths that clean.py must NEVER touch.
        "local/operator/modelrelay.exe": b"KEEP-OP",
        "local/backup-before-test/modelrelay.exe": b"KEEP-BK",
    }
    for rel, data in files.items():
        p = root / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(data)


class CleanToolTests(unittest.TestCase):
    def test_default_report_and_dry_run_are_non_destructive(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            seed_fake_repo(root)

            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = CLEAN.main([], repo_root=root)
            self.assertEqual(rc, 0)
            self.assertIn("Cargo build caches total:", buf.getvalue())
            self.assertTrue((root / "target/debug/modelrelay.pdb").is_file())

            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = CLEAN.main(["--all", "--dry-run"], repo_root=root)
            self.assertEqual(rc, 0)
            self.assertIn("[dry-run] would remove", buf.getvalue())
            self.assertTrue((root / "target/debug/modelrelay.pdb").is_file())
            self.assertTrue((root / "local/operator/modelrelay.exe").is_file())

    def test_duplicates_mode_removes_only_plugin_target_dirs(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            seed_fake_repo(root)

            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = CLEAN.main(["--duplicates"], repo_root=root)
            self.assertEqual(rc, 0)
            self.assertFalse((root / "plugins/lmstudio-backend/target").exists())
            self.assertFalse((root / "plugins/t3-code/target").exists())
            self.assertTrue((root / "target/debug/modelrelay.pdb").is_file())
            self.assertTrue((root / "local/lmstudio-plugin/debug/lmstudio.pdb").is_file())
            self.assertEqual((root / "local/operator/modelrelay.exe").read_bytes(), b"KEEP-OP")

    def test_debug_mode_preserves_release_and_operator(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            seed_fake_repo(root)

            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = CLEAN.main(["--debug"], repo_root=root)
            self.assertEqual(rc, 0)
            self.assertFalse((root / "target/debug").exists())
            self.assertFalse((root / "local/lmstudio-plugin/debug").exists())
            self.assertTrue((root / "target/release/modelrelay.exe").is_file())
            self.assertTrue((root / "local/lmstudio-plugin/release/lmstudio-backend.exe").is_file())
            self.assertEqual((root / "local/operator/modelrelay.exe").read_bytes(), b"KEEP-OP")
            self.assertEqual((root / "local/backup-before-test/modelrelay.exe").read_bytes(), b"KEEP-BK")

    def test_all_mode_preserves_operator_and_backups(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            seed_fake_repo(root)

            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = CLEAN.main(["--all"], repo_root=root)
            self.assertEqual(rc, 0)
            self.assertFalse((root / "target").exists())
            self.assertFalse((root / "local/lmstudio-plugin").exists())
            self.assertFalse((root / "local/opencode-provider-build").exists())
            self.assertFalse((root / "local/t3-code-build").exists())
            self.assertFalse((root / "local/mock-build").exists())
            self.assertFalse((root / "plugins/lmstudio-backend/target").exists())
            self.assertEqual((root / "local/operator/modelrelay.exe").read_bytes(), b"KEEP-OP")
            self.assertEqual((root / "local/backup-before-test/modelrelay.exe").read_bytes(), b"KEEP-BK")

    def test_sweep_without_cargo_sweep_reports_actionable_error(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            seed_fake_repo(root)

            err = io.StringIO()
            with redirect_stderr(err):
                rc = CLEAN.run_sweep(
                    repo_root=root,
                    days=14,
                    installed=False,
                    dry_run=True,
                    sweep_exe="",
                )
            self.assertEqual(rc, 1)
            self.assertIn("cargo install cargo-sweep", err.getvalue())
            self.assertTrue((root / "target/debug/modelrelay.pdb").is_file())

    def test_sweep_runs_installed_and_time_as_separate_passes(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            (root / "Cargo.toml").write_text("[workspace]\n", encoding="utf-8")
            (root / "target/debug").mkdir(parents=True, exist_ok=True)
            calls = []

            def fake_runner(cmd, *, cwd, env, check):
                calls.append((cmd, cwd, env["CARGO_TARGET_DIR"], check))
                return subprocess.CompletedProcess(cmd, 0)

            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = CLEAN.run_sweep(
                    repo_root=root,
                    days=14,
                    installed=True,
                    dry_run=True,
                    sweep_exe="cargo-sweep",
                    runner=fake_runner,
                )
            self.assertEqual(rc, 0)
            self.assertEqual(len(calls), 2)
            self.assertEqual(calls[0][0], ["cargo-sweep", "sweep", "--installed", "--dry-run"])
            self.assertEqual(calls[1][0], ["cargo-sweep", "sweep", "--time", "14", "--dry-run"])
            self.assertEqual(calls[0][2], str((root / "target").resolve()))

    def test_auto_sweep_triggers_only_locally_above_threshold_with_cargo_sweep(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            seed_fake_repo(root)
            calls = []

            def fake_runner(cmd, *, cwd, check):
                calls.append((cmd, cwd, check))
                return subprocess.CompletedProcess(cmd, 0)

            # Below threshold -> silent no-op.
            buf = io.StringIO()
            with redirect_stdout(buf):
                ran = TEST_RUNNER.maybe_sweep_build_caches(
                    repo_root=root,
                    threshold_gib=12.0,
                    env={},
                    sweep_exe="/usr/bin/cargo-sweep",
                    runner=fake_runner,
                )
            self.assertFalse(ran)
            self.assertEqual(calls, [])
            self.assertEqual(buf.getvalue(), "")

            # Above threshold on CI -> warn only, no sweep.
            buf = io.StringIO()
            with redirect_stdout(buf):
                ran = TEST_RUNNER.maybe_sweep_build_caches(
                    repo_root=root,
                    threshold_gib=0.0,
                    env={"CI": "true"},
                    sweep_exe="/usr/bin/cargo-sweep",
                    runner=fake_runner,
                )
            self.assertFalse(ran)
            self.assertEqual(calls, [])
            self.assertIn("tools/clean.py --sweep", buf.getvalue())

            # Above threshold with MODELRELAY_AUTO_SWEEP=0 -> warn only, no sweep.
            buf = io.StringIO()
            with redirect_stdout(buf):
                ran = TEST_RUNNER.maybe_sweep_build_caches(
                    repo_root=root,
                    threshold_gib=0.0,
                    env={"MODELRELAY_AUTO_SWEEP": "0"},
                    sweep_exe="/usr/bin/cargo-sweep",
                    runner=fake_runner,
                )
            self.assertFalse(ran)
            self.assertEqual(calls, [])

            # Above threshold without cargo-sweep -> actionable install hint, no sweep.
            buf = io.StringIO()
            with redirect_stdout(buf):
                ran = TEST_RUNNER.maybe_sweep_build_caches(
                    repo_root=root,
                    threshold_gib=0.0,
                    env={},
                    sweep_exe="",
                    runner=fake_runner,
                )
            self.assertFalse(ran)
            self.assertEqual(calls, [])
            self.assertIn("cargo install cargo-sweep", buf.getvalue())

            # Above threshold locally with cargo-sweep -> invokes clean.py --sweep --days 14 --installed.
            buf = io.StringIO()
            with redirect_stdout(buf):
                ran = TEST_RUNNER.maybe_sweep_build_caches(
                    repo_root=root,
                    threshold_gib=0.0,
                    env={},
                    sweep_exe="/usr/bin/cargo-sweep",
                    runner=fake_runner,
                )
            self.assertTrue(ran)
            self.assertEqual(len(calls), 1)
            cmd, cwd, check = calls[0]
            self.assertEqual(cmd[-5:], ["tools/clean.py", "--sweep", "--days", "14", "--installed"])
            self.assertEqual(cwd, root)
            self.assertFalse(check)


if __name__ == "__main__":
    unittest.main()

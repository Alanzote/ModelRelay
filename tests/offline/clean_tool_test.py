#!/usr/bin/env python3
"""Offline unit tests for tools/clean.py safe build-cache cleanup."""
from __future__ import annotations

import importlib.util
import io
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent.parent


def load_clean_module():
    spec = importlib.util.spec_from_file_location("modelrelay_clean", REPO_ROOT / "tools" / "clean.py")
    assert spec and spec.loader
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


CLEAN = load_clean_module()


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


if __name__ == "__main__":
    unittest.main()

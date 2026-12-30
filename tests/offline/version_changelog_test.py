#!/usr/bin/env python3
"""Offline unit tests for docs/changelog.d/ fragment validation, release roll-up, and cleanup."""
from __future__ import annotations

from contextlib import redirect_stderr, redirect_stdout
import importlib.util
import io
from pathlib import Path
import sys
import tempfile
import unittest

REPO_ROOT = Path(__file__).resolve().parent.parent.parent


def load_module(name: str, rel_path: str):
    spec = importlib.util.spec_from_file_location(name, REPO_ROOT / rel_path)
    assert spec is not None and spec.loader is not None
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


version_mod = load_module("modelrelay_version", "tools/version.py")
pkg_mod = load_module("modelrelay_package_release", "tools/package_release.py")


class ChangelogFragmentsTest(unittest.TestCase):
    def make_repo(self, changelog_text: str | None = None) -> Path:
        tmp = tempfile.TemporaryDirectory(prefix="mr-changelog-test-")
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        (root / "docs" / "changelog.d").mkdir(parents=True)
        (root / "docs" / "changelog.d" / "README.md").write_text(
            "# Changelog Fragments\n", encoding="utf-8"
        )
        default_changelog = (
            "# Changelog\n\n"
            "## [Unreleased]\n\n"
            "## [0.1.1] — 2026-12-29\n\n"
            "### Fixed\n"
            "- Prior fix.\n"
        )
        (root / "CHANGELOG.md").write_text(
            changelog_text if changelog_text is not None else default_changelog,
            encoding="utf-8",
        )
        return root

    def test_validates_fragment_filenames_and_non_empty_content(self) -> None:
        root = self.make_repo()
        frag_dir = root / "docs" / "changelog.d"
        (frag_dir / "mcp-reparse.fixed.md").write_text(
            "- **MCP:** Handle Windows reparse points.\n", encoding="utf-8"
        )
        (frag_dir / "bare-bullet.added.md").write_text(
            "**CLI:** Add changelog rollup.\n", encoding="utf-8"
        )

        fragments, errors = version_mod.list_changelog_fragments(root)
        self.assertEqual(errors, [])
        self.assertEqual(len(fragments), 2)
        by_name = {p.name: (cat, text) for p, cat, text in fragments}
        self.assertEqual(by_name["bare-bullet.added.md"], ("added", "- **CLI:** Add changelog rollup."))
        self.assertEqual(
            by_name["mcp-reparse.fixed.md"],
            ("fixed", "- **MCP:** Handle Windows reparse points."),
        )

        # Invalid filename and empty fragment are both caught fail-closed.
        (frag_dir / "bad-name.md").write_text("- oops\n", encoding="utf-8")
        (frag_dir / "empty.fixed.md").write_text("   \n\n", encoding="utf-8")
        _, bad_errors = version_mod.list_changelog_fragments(root)
        self.assertEqual(len(bad_errors), 2)
        self.assertTrue(any("bad-name.md" in e for e in bad_errors))
        self.assertTrue(any("empty.fixed.md" in e for e in bad_errors))

    def test_dry_run_and_apply_merge_unreleased_and_clean_fragments(self) -> None:
        root = self.make_repo(
            "# Changelog\n\n"
            "## [Unreleased]\n\n"
            "### Changed\n"
            "- **UI:** Existing unreleased change.\n\n"
            "## [0.1.1] — 2026-12-29\n\n"
            "### Fixed\n"
            "- Prior fix.\n"
        )
        frag_dir = root / "docs" / "changelog.d"
        f_added = frag_dir / "new-flag.added.md"
        f_fixed = frag_dir / "reparse-fix.fixed.md"
        f_added.write_text("- **CLI:** New flag.\n", encoding="utf-8")
        f_fixed.write_text("- **MCP:** Reparse fallback.\n", encoding="utf-8")

        # 1. package_release guard refuses while fragments remain.
        with self.assertRaises(SystemExit) as ctx:
            pkg_mod.assert_no_unconsumed_changelog_fragments("0.1.2", repo_root=root)
        self.assertIn("unconsumed fragment(s)", str(ctx.exception))

        # 2. Dry-run leaves CHANGELOG.md and fragments untouched.
        before = (root / "CHANGELOG.md").read_text(encoding="utf-8")
        dry_out = io.StringIO()
        with redirect_stdout(dry_out):
            rc_dry = version_mod.cmd_changelog(
                "0.1.2",
                release_date="2026-12-31",
                summary="Quality release.",
                dry_run=True,
                repo_root=root,
            )
        self.assertEqual(rc_dry, 0)
        self.assertIn("docs/changelog.d/new-flag.added.md", dry_out.getvalue())
        self.assertEqual((root / "CHANGELOG.md").read_text(encoding="utf-8"), before)
        self.assertTrue(f_added.exists() and f_fixed.exists())

        # 3. Apply writes grouped section, empties [Unreleased], and deletes consumed fragments.
        apply_out = io.StringIO()
        with redirect_stdout(apply_out):
            rc_apply = version_mod.cmd_changelog(
                "0.1.2",
                release_date="2026-12-31",
                summary="Quality release.",
                dry_run=False,
                repo_root=root,
            )
        self.assertEqual(rc_apply, 0)
        self.assertIn("removed 2 fragment file(s)", apply_out.getvalue())
        self.assertFalse(f_added.exists())
        self.assertFalse(f_fixed.exists())
        self.assertTrue((frag_dir / "README.md").exists())
        self.assertEqual([p.name for p in frag_dir.iterdir()], ["README.md"])

        # Guard now passes cleanly.
        pkg_mod.assert_no_unconsumed_changelog_fragments("0.1.2", repo_root=root)

        updated = (root / "CHANGELOG.md").read_text(encoding="utf-8")
        expected_top = (
            "# Changelog\n\n"
            "## [Unreleased]\n\n"
            "## [0.1.2] — 2026-12-31\n\n"
            "Quality release.\n\n"
            "### Added\n"
            "- **CLI:** New flag.\n\n"
            "### Changed\n"
            "- **UI:** Existing unreleased change.\n\n"
            "### Fixed\n"
            "- **MCP:** Reparse fallback.\n\n"
            "## [0.1.1] — 2026-12-29\n"
        )
        self.assertTrue(updated.startswith(expected_top), f"Unexpected CHANGELOG.md:\n{updated}")

        # 4. Re-running for an already-released version or with no entries both fail closed.
        dup_err = io.StringIO()
        with redirect_stderr(dup_err):
            self.assertEqual(
                version_mod.cmd_changelog("0.1.2", release_date="2026-12-31", repo_root=root),
                1,
            )
        self.assertIn("already contains", dup_err.getvalue())

        empty_err = io.StringIO()
        with redirect_stderr(empty_err):
            self.assertEqual(
                version_mod.cmd_changelog("0.1.3", release_date="2026-12-31", repo_root=root),
                1,
            )
        self.assertIn("No changelog fragments found", empty_err.getvalue())


if __name__ == "__main__":
    unittest.main()

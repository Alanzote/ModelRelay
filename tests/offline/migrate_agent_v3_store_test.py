#!/usr/bin/env python3
"""Offline unit and end-to-end verification tests for tools/migrate_agent_v3_store.py.

Validates both pure Python conversion behavior and exact byte-for-byte checksum
parity against the compiled `modelrelay.exe mcp` binary (`mr_status` + `mr_review`).
"""

from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

REPO_ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(REPO_ROOT / "tests"))
sys.path.insert(0, str(REPO_ROOT / "tools"))
from _platform import exe_name  # noqa: E402
import migrate_agent_v3_store as mig  # noqa: E402


def find_modelrelay_exe() -> Path:
    binary = exe_name("modelrelay")
    for rel in (f"target/debug/{binary}", f"target/release/{binary}"):
        candidate = REPO_ROOT / rel
        if candidate.is_file():
            return candidate
    raise FileNotFoundError(f"{binary} not found under target/debug or target/release")


def run_git(repo: Path, *args: str) -> str:
    proc = subprocess.run(
        ["git", *args],
        cwd=str(repo),
        capture_output=True,
        text=True,
        check=True,
    )
    return proc.stdout.strip()


def make_legacy_state(baseline: str, *, closed: bool = True, batch: str = "S47") -> bytes:
    plan = {
        "schema": "v3-alpha",
        "batch": batch,
        "baseline": baseline,
        "protected": [],
        "tasks": [
            {
                "id": "T1",
                "objective": "Verify legacy store migration",
                "operations": [{"path": "hello.txt", "op": "modify", "predicate": None}],
                "needs": [],
                "checks": ["check"],
                "deliverables": ["hello.txt"],
                "dependencies": [],
                "workspaces": [],
                "estimateMinutes": 15,
                "attempts": 1,
                "facts": [],
                "milestones": [],
                "previewPaths": [],
            }
        ],
    }
    binding = mig.git_blob_sha1(mig.compact_json_bytes(plan))
    state = {
        "plan": plan,
        "binding": binding,
        "started": 1700000000,
        "cursor": 1 if closed else 0,
        "records": [
            {
                "v31": True,
                "skill_hash": "a" * 64,
                "activated": 1700000001,
                "permit_digest": "b" * 40,
                "submitted_at": 1700000010,
                "settled_at": 1700000020 if closed else None,
                "progress": [],
                "submitted": None,
                "seal": None,
                "before": {},
                "after": {},
                "receipt": None,
                "changes": [],
                "findings": [],
                "approved": {},
                "scratch": "",
            }
        ],
        "base": {},
        "blocked": False,
        "closed": closed,
        "acceptance": (
            {
                "batch": batch,
                "nativeSettled": True,
                "pending": 0,
                "scopeReviewed": True,
                "checksPassed": True,
                "reason": "legacy accepted batch",
            }
            if closed
            else None
        ),
        "head": baseline,
        "amendments": [
            {
                "planHash": binding,
                "batch": batch,
                "taskId": "T1",
                "revision": 1,
                "timestamp": 1700000015,
                "reason": "historical amendment",
                "findings": [],
                "workspaces": [],
                "paths": [],
                "operations": [],
                "fileHashes": {},
                "revalidationOutcome": "submitted",
            }
        ],
    }
    checksum = mig.git_blob_sha1(mig.compact_json_bytes(state))
    return mig.compact_json_bytes([checksum, state])


def mcp_call(exe: Path, env: dict[str, str], requests: list[dict]) -> list[dict]:
    stdin_payload = "".join(json.dumps(req) + "\n" for req in requests)
    proc = subprocess.run(
        [str(exe), "mcp"],
        input=stdin_payload,
        capture_output=True,
        text=True,
        env=env,
        check=True,
        timeout=20,
    )
    return [json.loads(line) for line in proc.stdout.splitlines() if line.strip()]


class MigrateAgentV3StoreTests(unittest.TestCase):
    def test_dry_run_and_apply_roundtrip_with_real_mcp_server(self) -> None:
        exe = find_modelrelay_exe()
        with tempfile.TemporaryDirectory(prefix="mr-migrate-test-") as td:
            root = Path(td)
            repo = root / "repo"
            repo.mkdir()
            run_git(repo, "init", "-q")
            run_git(repo, "config", "user.email", "test@example.com")
            run_git(repo, "config", "user.name", "Test")
            (repo / "hello.txt").write_text("hi\n", encoding="utf-8")
            run_git(repo, "add", "hello.txt")
            run_git(repo, "commit", "-q", "-m", "init")
            head = run_git(repo, "rev-parse", "HEAD")

            src_root = root / "agent-v3"
            dst_root = root / "batches"
            repo_key = mig.canonical_repo_key(repo)
            src_store = src_root / repo_key
            src_store.mkdir(parents=True)

            legacy_bytes = make_legacy_state(head, closed=True, batch="S47")
            (src_store / "current.json").write_bytes(legacy_bytes)
            (src_store / "batch-S47.json").write_bytes(legacy_bytes)
            scratch = src_store / "scratch-S47.T1"
            scratch.mkdir()
            (scratch / "notes.md").write_text("scratch note\n", encoding="utf-8")

            # Dry-run leaves destination untouched.
            rc = mig.main([
                "--source", str(src_root),
                "--dest", str(dst_root),
                "--project", str(repo),
            ])
            self.assertEqual(rc, 0)
            self.assertFalse(dst_root.exists())

            # Apply converts non-destructively.
            rc = mig.main([
                "--source", str(src_root),
                "--dest", str(dst_root),
                "--project", str(repo),
                "--apply",
            ])
            self.assertEqual(rc, 0)
            self.assertTrue((src_store / "current.json").is_file())
            self.assertTrue((dst_root / repo_key / "current.json").is_file())
            self.assertTrue((dst_root / repo_key / "batch-S47.json").is_file())
            self.assertEqual(
                (dst_root / repo_key / "scratch-S47.T1" / "notes.md").read_text(encoding="utf-8"),
                "scratch note\n",
            )

            # Verify converted JSON schema, stripped v31, and updated amendment planHash.
            _, converted_state = json.loads((dst_root / repo_key / "current.json").read_text(encoding="utf-8"))
            self.assertEqual(converted_state["plan"]["schema"], 1)
            self.assertNotIn("v31", converted_state["records"][0])
            self.assertEqual(
                converted_state["amendments"][0]["planHash"],
                converted_state["binding"],
            )

            # Real compiled modelrelay.exe mcp loads and verifies the converted store!
            env = dict(os.environ, MODELRELAY_AGENT_HOME=str(dst_root))
            replies = mcp_call(
                exe,
                env,
                [
                    {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}},
                    {
                        "jsonrpc": "2.0",
                        "id": 2,
                        "method": "tools/call",
                        "params": {
                            "name": "mr_status",
                            "arguments": {"project": str(repo)},
                        },
                    },
                    {
                        "jsonrpc": "2.0",
                        "id": 3,
                        "method": "tools/call",
                        "params": {
                            "name": "mr_review",
                            "arguments": {"project": str(repo), "batch": "S47"},
                        },
                    },
                ],
            )
            status_body = json.loads(replies[1]["result"]["content"][0]["text"])
            self.assertTrue(status_body["ok"], status_body)
            self.assertEqual(status_body["schema"], 1)
            self.assertEqual(status_body["batch"], "S47")
            self.assertEqual(status_body["state"], "accepted")

            review_body = json.loads(replies[2]["result"]["content"][0]["text"])
            self.assertTrue(review_body["ok"], review_body)
            self.assertEqual(review_body["schema"], 1)
            self.assertEqual(review_body["batch"], "S47")
            self.assertEqual(len(review_body["amendments"]), 1)

    def test_refuses_active_batch_corrupt_checksum_and_pending_file(self) -> None:
        with tempfile.TemporaryDirectory(prefix="mr-migrate-guard-") as td:
            root = Path(td)
            src = root / "src"
            dst = root / "dst"
            store = src / ("1" * 40)
            store.mkdir(parents=True)

            # Active batch refused by default, permitted with --allow-active.
            (store / "current.json").write_bytes(make_legacy_state("a" * 40, closed=False, batch="B1"))
            with self.assertRaisesRegex(ValueError, "active/unclosed"):
                mig.migrate_repo_dir(store, dst / ("1" * 40), apply=False, force=False, allow_active=False)
            rep = mig.migrate_repo_dir(store, dst / ("1" * 40), apply=True, force=False, allow_active=True)
            self.assertEqual(rep["files"][0]["new_schema"], 1)

            # Existing destination refused without --force.
            with self.assertRaises(FileExistsError):
                mig.migrate_repo_dir(store, dst / ("1" * 40), apply=True, force=False, allow_active=True)

            # Interrupted pending.json refused.
            (store / "pending.json").write_text("partial", encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "pending.json"):
                mig.migrate_repo_dir(store, dst / ("2" * 40), apply=False, force=False, allow_active=True)
            (store / "pending.json").unlink()

            # Tampered checksum refused.
            tampered = json.loads((store / "current.json").read_text(encoding="utf-8"))
            tampered[0] = "0" * 40
            (store / "current.json").write_text(json.dumps(tampered), encoding="utf-8")
            with self.assertRaisesRegex(ValueError, "checksum mismatch"):
                mig.migrate_repo_dir(store, dst / ("3" * 40), apply=False, force=False, allow_active=True)


if __name__ == "__main__":
    unittest.main()

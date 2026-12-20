"""Black-box skill management checks, isolated from installed applications."""
import concurrent.futures
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


V1_PIN = "bf4f9c47990e01670d3437ed7770fe3d68d995edbb0d44aec4c45f0977642194"
V2_PIN = "62a3c54a4c392c82f9e9667587e6d6ec3d86aacef6a54e6c16562dc942e7b61b"
V21_PIN = "39aa80710691904feed7709ccf4a6c31832ed8166cd8825a10e472e31206c3b4"
V23_PIN = "3a3281fc587c41062bb1b4631b9709eff044b3b1185558a4d0281e3e94f29015"
V22_PIN = "115ae400aed18d79a7d75d563a2b1f1570d1e6351307d7c2357c6b2d8b77c2df"
PIN = "9bcaa9713446e39962a578344a0a33b67355284be3b7e7776744fc9bfc7c8dc9"
V26_PIN = "76d3efe225bdbb9be5ba0d824b458cb32fce715cbf76d0a2d8ddbfd3b486d368"
V25_PIN = "adc539a38bd45a2fba3ad68ab8b72c2e24505432aabe0dcbca46eb84310cf3de"
V24_PIN = "62ef46abf332c0466e0bbcdf742cb4481e15ff40e609cf5f71651625370ac952"
ROLES = ("architect", "coordinator", "developer")
FILES = tuple(Path("modelrelay-" + role) / "SKILL.md" for role in ROLES)


def package(directory, binary=Path("target/debug/modelrelay.exe"), *, version="v2.7"):
    directory.mkdir()
    cli = directory / "modelrelay.exe"
    shutil.copyfile(binary, cli)
    renderer = "tools/render_roles_" + version.replace(".", "_") + ".py"
    bundle = directory / ("skills-" + version)
    subprocess.run([sys.executable, "-B", renderer, bundle],
                   check=True, capture_output=True, timeout=10)
    raw = (bundle / "manifest.json").read_bytes()
    assert hashlib.sha256(raw).hexdigest() == {"v2.1": V21_PIN, "v2.2": V22_PIN, "v2.3": V23_PIN, "v2.4": V24_PIN, "v2.5": V25_PIN, "v2.6": V26_PIN, "v2.7": PIN}[version]
    manifest = json.loads(raw)
    assert manifest["version"] == version
    routes = dict(architect="modelrelay/architect", developer="modelrelay/developer",
                  coordinator="modelrelay/developer")
    if version in ("v2.3", "v2.4", "v2.5", "v2.6", "v2.7"):
        routes["research"] = dict(architect="modelrelay/architect",
                                  coordinator="modelrelay/architect")
    assert manifest["routes"] == routes
    assert manifest["outputs"] == {
        f.as_posix(): hashlib.sha256((bundle / f).read_bytes()).hexdigest() for f in FILES}
    return cli, bundle


def command(cli, action, project, answer="", ok=True, implicit=False):
    args = [cli, "skills", action]
    if not implicit:
        args.append(project)
    result = subprocess.run(args, input=answer, capture_output=True, text=True,
                            cwd=project if implicit else cli.parent, timeout=10)
    output = result.stdout + result.stderr
    if (result.returncode == 0) != ok:
        raise AssertionError((action, result.returncode, output[-400:]))
    return output


def snapshot(root):
    return {p.relative_to(root): None if p.is_dir() else p.read_bytes() for p in root.rglob("*")}


class Skills(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(dir="local")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.cli, self.bundle = package(self.root / "portable")
        self.project = self.root / "sample project"
        self.project.mkdir()
        self.skills = self.project / ".opencode/skills"
        self.other = self.skills / "another-skill/SKILL.md"
        self.other.parent.mkdir(parents=True)
        self.other.write_bytes(b"private unrelated skill")

    def cmd(self, action, *args, **kwargs):
        return command(self.cli, action, self.project, *args, **kwargs)

    def test_v21_standalone_roles(self):
        _, old = package(self.root / "historical", version="v2.1")
        self.check_standalone_roles(old, "v2.1")

    def test_v22_standalone_roles(self):
        _, old = package(self.root / "historical", version="v2.2")
        self.check_standalone_roles(old, "v2.2")

    def test_v23_standalone_roles(self):
        _, old = package(self.root / "historical", version="v2.3")
        self.check_research_roles(old, "v2.3")

    def test_v24_standalone_roles(self):
        _, old = package(self.root / "historical", version="v2.4")
        self.check_completion_roles(old, "v2.4")

    def test_v25_standalone_roles(self):
        _, old = package(self.root / "historical", version="v2.5")
        self.check_completion_roles(old, "v2.5")
        architect, coord, dev = [(old / f).read_text(encoding="utf8") for f in FILES]
        for doc in (architect, coord, dev):
            for field in ("deadlineUtc", "workMinutes", "investigateMinutes", "checkpointMinutes"):
                self.assertIn(field, doc)
            for rule in ("Attempts are separate", "Never reset on retry or resume",
                         "Before a reread", "without new evidence", "stop immediately",
                         "preserve partial work", "No checkpoint messages", "no host timer",
                         "elapsed minutes used/allowed", "working context only", "native approvals"):
                self.assertIn(rule, doc)
        for doc in (architect, coord):
            self.assertIn("remaining allowance in every brief", doc)
            self.assertIn("reconcile pending work first, even after expiry", doc)
        self.assertIn("one independently verifiable outcome", architect)

    def test_v26_standalone_roles(self):
        _, old = package(self.root / "historical", version="v2.6")
        self.check_completion_roles(old, "v2.6")
        architect, coord, dev = [(old / f).read_text(encoding="utf8") for f in FILES]
        for doc in (architect, coord, dev):
            for field in ("deadlineUtc", "workMinutes", "investigateMinutes", "checkpointMinutes"):
                self.assertIn(field, doc)
            for rule in ("Attempts are separate", "Never reset on retry or resume",
                         "Before a reread", "without new evidence", "stop immediately",
                         "preserve partial work", "No checkpoint messages", "no host timer",
                         "elapsed minutes used/allowed", "working context only", "native approvals"):
                self.assertIn(rule, doc)
        for doc in (architect, coord):
            self.assertIn("remaining allowance in every brief", doc)
            self.assertIn("reconcile pending work first, even after expiry", doc)
        self.assertIn("one independently verifiable outcome", architect)

        self.assertIn("Self-correct ordinary", dev)
        self.assertIn("Critical conflicts stop", coord)
        self.assertIn("CTest suite", architect)

    def test_v27_roles(self):
        self.check_completion_roles(self.bundle, "v2.7")
        architect, coord, dev = [(self.bundle / f).read_text(encoding="utf8") for f in FILES]
        for doc in (architect, coord, dev):
            self.assertNotIn("investigateMinutes", doc)
            self.assertIn("batchMinutes", doc)
            self.assertIn("without new evidence", doc)
        self.assertIn("modelrelay-verify result FILE ID EVIDENCE", architect)
        self.assertIn("Never commit, stage or reset", dev)
        self.assertIn("Do not run the verifier", coord)

    def test_v26_update_and_rollback(self):
        self.previous_release("v2.6", "tools/render_roles_v2_6.py", V26_PIN)

    def test_v25_update_and_rollback(self):
        self.previous_release("v2.5", "tools/render_roles_v2_5.py", V25_PIN)

    def check_completion_roles(self, bundle, version):
        self.check_research_roles(bundle, version)

        architect, coord, dev = [(bundle / f).read_text(encoding="utf8") for f in FILES]
        for doc in (architect, coord, dev):
            self.assertIn("READY is intermediate", doc)
            self.assertIn("same turn", doc)
            self.assertIn("DONE ref", doc)
            self.assertIn("FAILED ref", doc)
        for doc in (architect, coord):
            self.assertIn("Never replace pending background work", doc)
            self.assertIn("pendingBackgroundTasks and descendant settlement before advancing", doc)
            self.assertIn("late wakes", doc)
            self.assertIn("Ambiguity forbids retry", doc)
        self.assertIn("bounded research chunks", architect)
        self.assertNotIn("BATCH_COMPLETE BATCH_COMPLETE", coord)

    def check_research_roles(self, bundle, version):
        self.check_standalone_roles(bundle, version)
        architect, coord, dev = [(bundle / path).read_text(encoding="utf8") for path in FILES]
        leaf, root = architect.split("## Root only")
        self.assertIn("No edits, delegation", leaf)
        self.assertIn("uncertainty", leaf)
        self.assertIn("directly to a read-only Architect", root)
        self.assertIn("one Coordinator", root)
        self.assertIn("Developer directly", root)
        self.assertIn("research leaf", coord)
        self.assertIn("Reject mixed phases", coord)
        self.assertNotIn("## Root only", dev)
        for doc in (architect, coord):
            for role in ("Architect", "Coordinator"):
                self.assertIn("Research " + role + ": modelrelay/architect", doc)
            self.assertIn("Coordinator: modelrelay/developer", doc)
            self.assertIn("explicit research leaf mode", doc)

    def check_standalone_roles(self, bundle, version):
        historical = version == "v2.1"
        source = Path("roles") / version
        renderer = "tools/render_roles_" + version.replace(".", "_") + ".py"
        _, other = package(self.root / "second", version=version)
        self.assertEqual(snapshot(bundle), snapshot(other))
        manifest = json.loads((bundle / "manifest.json").read_bytes())
        self.assertEqual(set(manifest["inputs"]), {
            renderer, *(f.as_posix() for f in source.iterdir())})
        architect = (bundle / FILES[0]).read_text(encoding="utf8")
        for child in FILES[1:]:
            self.assertIn(child.as_posix() + " " + manifest["outputs"][child.as_posix()], architect)
        for name, digest in manifest["inputs"].items():
            self.assertEqual(hashlib.sha256(Path(name).read_bytes()).hexdigest(), digest)
        for role, path in zip(ROLES, FILES):
            doc = (bundle / path).read_text(encoding="utf8")
            self.assertTrue(doc.startswith("---\nname: modelrelay-" + role + "\n"))
            self.assertIn("ModelRelay " + version + " | Active role: " + role.title(), doc)
            if historical:
                self.assertIn("READY v2.1 batch/task/attempt assignedRef role actualRoute verifiedHash", doc)
                self.assertIn("Quote that exact READY line", doc)
                self.assertIn("Never repeat HEAD, git status", doc)
                if role == "architect":
                    self.assertIn("Missing or wrong receipt means BATCH_REJECTED", doc)
                if role == "coordinator":
                    self.assertIn("Never rerun worker tests", doc)
            else:
                self.assertIn(f"READY {version} batch/task/attempt role actualRoute hash8", doc)
                self.assertNotIn("assignedRef", doc)
                self.assertNotIn("Quote that exact READY", doc)
                self.assertIn("full SHA-256 match against assigned 64 hex", doc)
                self.assertIn("first 8 lowercase hex for reporting only", doc)
                self.assertIn("Never repeat READY at completion", doc)
                if role == "coordinator":
                    self.assertIn("After your skill hash use native records only", doc)
                    self.assertIn("No shell, files, baseline checks", doc)
                if role == "developer":
                    self.assertIn("DONE ref or FAILED ref", doc)
                    self.assertIn("inspect scoped diff", doc)
                if role == "architect":
                    self.assertIn("Independently verify integrated diff", doc)
            self.assertIn("skill", doc)
            self.assertNotIn("WAIT_TOKEN", doc)
            if role == "developer":
                self.assertNotIn("delegate_task", doc)
            else:
                token = "AWAITING_BATCH_RESULT" if role == "architect" else "AWAITING_REMAINING_TASKS"
                self.assertIn(token, doc)
                if historical:
                    self.assertIn("No more tools", doc)
                else:
                    self.assertIn("No tools or summaries until native wake", doc)
                    self.assertIn("wrong evidence fails batch even if tests pass", doc)
            for candidate in ROLES:
                self.assertEqual("\n# " + candidate.title() + "\n" in doc, candidate == role)
            self.assertNotIn("modelrelay/qwen-", doc)
        for path in source.glob("*.md"):
            if path.name != "t3-opencode.md":
                for vendor in ("OpenCode", "T3 Code", "LM Studio", "qwen-"):
                    self.assertNotIn(vendor, path.read_text(encoding="utf8"))

    def check_installed(self):
        for path in FILES:
            self.assertEqual((self.skills / path).read_bytes(), (self.bundle / path).read_bytes())
        self.assertFalse((self.skills / "manifest.json").exists())
        self.assertEqual(self.other.read_bytes(), b"private unrelated skill")

    def test_plan_decline_and_default_project(self):
        before = snapshot(self.root)
        preview = self.cmd("plan", implicit=True)
        for role in ROLES:
            self.assertIn("modelrelay-" + role, preview)
        for answer in ("", "yes\n", "APPLY extra\n"):
            self.cmd("install", answer, ok=False)
        self.assertEqual(snapshot(self.root), before)
        self.cmd("install", "APPLY\n", implicit=True)
        self.check_installed()
        self.cmd("status")
        before = snapshot(self.root)
        for action in ("install", "update", "plan", "status"):
            self.cmd(action)
        self.assertEqual(snapshot(self.root), before)

    def test_uninstall_and_rollback(self):
        self.cmd("install", "APPLY\n")
        self.cmd("uninstall", "APPLY\n")
        self.assertEqual(list(self.skills.iterdir()), [self.other.parent])
        self.cmd("rollback", "APPLY\n")
        self.check_installed()

    def test_rollback_install_and_preserve_unrelated_changes(self):
        self.cmd("install", "APPLY\n")
        self.other.write_bytes(b"changed after install")
        self.cmd("rollback", "APPLY\n")
        self.assertEqual(list(self.skills.iterdir()), [self.other.parent])
        self.assertEqual(self.other.read_bytes(), b"changed after install")

    def test_never_adopt_identical_files(self):
        path = FILES[-1]
        (self.skills / path).parent.mkdir()
        shutil.copyfile(self.bundle / path, self.skills / path)
        before = snapshot(self.project)
        self.cmd("install", "APPLY\n", ok=False)
        self.assertEqual(snapshot(self.project), before)

    def test_conflict_keeps_every_file(self):
        self.cmd("install", "APPLY\n")
        (self.skills / FILES[-1]).write_bytes(b"private user edits")
        before = snapshot(self.root)
        for action in ("install", "update", "uninstall", "rollback"):
            self.assertNotIn("private user edits", self.cmd(action, "APPLY\n", ok=False))
            self.assertEqual(snapshot(self.root), before)

    def test_unowned_neighbor_within_skill(self):
        self.cmd("install", "APPLY\n")
        extra = (self.skills / FILES[1]).parent / "notes.txt"
        extra.write_bytes(b"unowned")
        before = snapshot(self.project)
        self.cmd("uninstall", "APPLY\n", ok=False)
        self.assertEqual(snapshot(self.project), before)

    def test_invalid_release_cannot_install(self):
        before = snapshot(self.project)
        for item in (Path("manifest.json"), *FILES):
            path = self.bundle / item
            raw = path.read_bytes()
            path.write_bytes(raw + b" ")
            self.cmd("install", "APPLY\n", ok=False)
            self.assertEqual(snapshot(self.project), before)
            path.write_bytes(raw)

    def test_hardlinked_file(self):
        self.cmd("install", "APPLY\n")
        os.link(self.skills / FILES[0], self.root / "external.md")
        before = snapshot(self.root)
        self.cmd("uninstall", "APPLY\n", ok=False)
        self.assertEqual(snapshot(self.root), before)

    def receipt(self):
        path, = (self.cli.parent / "skill-state").glob("*/receipt.json")
        return path

    def test_v1_update_and_rollback(self):
        self.previous_release("v1", "tools/render_roles.py", V1_PIN)

    def test_v2_update_and_rollback(self):
        self.previous_release("v2", "tools/render_roles_v2.py", V2_PIN)

    def test_v21_update_and_rollback(self):
        self.previous_release("v2.1", "tools/render_roles_v2_1.py", V21_PIN)

    def test_v22_update_and_rollback(self):
        self.previous_release("v2.2", "tools/render_roles_v2_2.py", V22_PIN)

    def test_v24_update_and_rollback(self):
        self.previous_release("v2.4", "tools/render_roles_v2_4.py", V24_PIN)

    def test_v23_update_and_rollback(self):
        self.previous_release("v2.3", "tools/render_roles_v2_3.py", V23_PIN)

    def previous_release(self, version, renderer, pin):
        self.cmd("install", "APPLY\n")
        # Use the actual previous role bytes and manifest in a disposable receipt.
        prior = self.root / version
        subprocess.run([sys.executable, "-B", renderer, prior],
                       check=True, capture_output=True, timeout=10)
        self.assertEqual(hashlib.sha256((prior / "manifest.json").read_bytes()).hexdigest(), pin)
        path = self.receipt()
        data = json.loads(path.read_bytes())
        data["current"]["manifest"] = pin
        for item, relative in zip(data["current"]["files"], FILES):
            old = (prior / relative).read_bytes()
            item["text"] = old.decode()
            item["sha256"] = hashlib.sha256(old).hexdigest()
            (self.skills / relative).write_bytes(old)
        path.write_bytes(json.dumps(data).encode())
        previous = snapshot(self.skills)
        self.assertIn("stale", self.cmd("plan"))
        self.assertIn("Installed " + version + "  " + pin, self.cmd("status"))
        self.cmd("install", "APPLY\n", ok=False)
        self.cmd("update", "\n", ok=False)
        self.assertEqual(snapshot(self.skills), previous)
        self.cmd("update", "APPLY\n")
        self.check_installed()
        self.assertIn("Installed v2.7  " + PIN, self.cmd("status"))
        # A forged backup with a self-consistent digest must still fail release verification.
        saved = path.read_bytes()
        modified = json.loads(saved)
        item = modified["previous"]["files"][0]
        item["text"] += " "
        item["sha256"] = hashlib.sha256(item["text"].encode()).hexdigest()
        path.write_bytes(json.dumps(modified).encode())
        baseline = snapshot(self.root)
        self.cmd("rollback", "APPLY\n", ok=False)
        self.assertEqual(snapshot(self.root), baseline)
        path.write_bytes(saved)
        self.cmd("rollback", "APPLY\n")
        self.assertEqual(snapshot(self.skills), previous)
        self.assertIn("Installed " + version + "  " + pin, self.cmd("status"))
        self.cmd("rollback", "APPLY\n", ok=False)

    def test_interrupted_state_blocks_writes(self):
        self.cmd("install", "APPLY\n")
        pending = self.receipt().with_name("pending.json")
        pending.write_bytes(b"{")
        before = snapshot(self.root)
        self.cmd("uninstall", "APPLY\n", ok=False)
        self.assertEqual(snapshot(self.root), before)

    def test_edit_during_preview_is_preserved(self):
        self.cmd("install", "APPLY\n")
        with subprocess.Popen([self.cli, "skills", "uninstall", self.project],
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE) as proc:
            def preview():
                return any(b"APPLY" in line for line in proc.stdout)

            with concurrent.futures.ThreadPoolExecutor(1) as pool:
                try:
                    self.assertTrue(pool.submit(preview).result(timeout=5))
                    (self.skills / FILES[-1]).write_bytes(b"edit during preview")
                    before = snapshot(self.root)
                    proc.communicate(b"APPLY\n", timeout=5)
                    self.assertNotEqual(proc.returncode, 0)
                    self.assertEqual(snapshot(self.root), before)
                finally:
                    if proc.poll() is None:
                        proc.kill()

    def test_partial_uninstall_restores_files(self):
        self.cmd("install", "APPLY\n")
        before = snapshot(self.root)
        # Windows denies deletion of the last file while this read handle is open.
        with (self.skills / FILES[-1]).open("rb"):
            self.cmd("uninstall", "APPLY\n", ok=False)
        self.assertEqual(snapshot(self.root), before)
        self.cmd("status")

    def test_junction_not_followed(self):
        # Create a test-owned reparse point. Only remove the junction itself.
        target = self.root / "elsewhere"
        target.mkdir()
        link = self.skills / FILES[-1].parent
        subprocess.run(["powershell.exe", "-NoProfile", "-Command",
                        "New-Item -ItemType Junction -Path $env:LINK_PATH "
                        "-Target $env:LINK_TARGET -ErrorAction Stop | Out-Null"],
                       env=dict(os.environ, LINK_PATH=str(link), LINK_TARGET=str(target)),
                       check=True, timeout=10)
        try:
            self.cmd("install", "APPLY\n", ok=False)
            self.assertFalse(list(target.iterdir()))
            self.assertFalse((self.skills / FILES[0]).exists())
        finally:
            link.rmdir()


if __name__ == "__main__":
    unittest.main()

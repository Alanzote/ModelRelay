"""Black-box embedded skill management checks, isolated from installed applications."""
import concurrent.futures
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


ROLES = ("architect", "coordinator", "developer")
FILES = tuple(Path("modelrelay-" + role) / "SKILL.md" for role in ROLES)
V32_OUTPUTS = {
    "modelrelay-architect/SKILL.md": "43ae8a03a60db0126f7ab14c214faba1dac43e5107c3b1dede6e8be0bfcc225a",
    "modelrelay-coordinator/SKILL.md": "938ad7a8459516ed7d2e10a837a31ea4ab3be8f88b6debaa94e17b479bd9f788",
    "modelrelay-developer/SKILL.md": "b0e33694a2d723a6a554fd1ec66f0dff8a55aa9e8ca58bc7000441fbd9f6519e",
}


def package(directory, binary=Path("target/debug/modelrelay.exe")):
    directory.mkdir()
    cli = directory / "modelrelay.exe"
    shutil.copyfile(binary, cli)
    return cli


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
        self.cli = package(self.root / "portable")
        self.project = self.root / "sample project"
        self.project.mkdir()
        self.skills = self.project / ".opencode/skills"
        self.other = self.skills / "another-skill/SKILL.md"
        self.other.parent.mkdir(parents=True)
        self.other.write_bytes(b"private unrelated skill")

    def cmd(self, action, *args, **kwargs):
        return command(self.cli, action, self.project, *args, **kwargs)

    def check_installed(self):
        for path in FILES:
            raw = (self.skills / path).read_bytes()
            self.assertEqual(hashlib.sha256(raw).hexdigest(), V32_OUTPUTS[path.as_posix()])
        self.assertFalse((self.skills / "manifest.json").exists())
        self.assertEqual(self.other.read_bytes(), b"private unrelated skill")

    def receipt(self):
        path, = (self.cli.parent / "skill-state").glob("*/receipt.json")
        return path

    def test_embedded_v32_hashes_and_contract_clauses(self):
        self.cmd("install", "APPLY\n")
        self.check_installed()
        architect, coordinator, developer = [
            (self.skills / f).read_text(encoding="utf8") for f in FILES
        ]
        self.assertIn(V32_OUTPUTS["modelrelay-coordinator/SKILL.md"], architect)
        self.assertIn(V32_OUTPUTS["modelrelay-developer/SKILL.md"], architect)
        for clause in (
            "READY Architect v3.2",
            "ZERO tool calls after delegate_task",
            "AG plan --validate FILE",
            "undeclared_ignored_dirs",
            "AG accept-settled",
            "never dispatch parallel direct research leaves",
            "never run skill and hash in parallel",
            "Never inspect external repositories",
            "--permit-file",
            "ModelRelay-Agent (AG) role boundaries",
            "### Recovery paths",
            "Lost one-use permit on a submitted assignment",
            "AG abandon BATCH --native-settled",
            "AG approve REF --native-settled",
        ):
            self.assertIn(clause, architect)
        for clause in (
            "never run skill and hash in parallel",
            "ZERO tool calls after delegate_task",
            "--permit-file",
            "ModelRelay-Agent (AG) role boundaries",
            "### Coordinator escalations and recovery",
            "architect_approval",
            "AG block BATCH (no extra flags)",
        ):
            self.assertIn(clause, coordinator)
        for clause in (
            "check AG status <BATCH> once",
            "never run skill and hash in parallel",
            "Write large command or probe outputs to external scratch",
            "ModelRelay-Agent (AG) role boundaries",
            "Developer recovery paths and stopping rules",
            "correct_submission",
            "AG resume REF",
        ):
            self.assertIn(clause, developer)

    def test_plan_decline_and_default_project(self):
        before = snapshot(self.root)
        preview = self.cmd("plan", implicit=True)
        for role in ROLES:
            self.assertIn("modelrelay-" + role, preview)
        self.assertIn("Available release v3.2", preview)
        for answer in ("", "yes\n", "APPLY extra\n"):
            self.cmd("install", answer, ok=False)
        self.assertEqual(snapshot(self.root), before)
        self.cmd("install", "APPLY\n", implicit=True)
        self.check_installed()
        status = self.cmd("status")
        self.assertIn("Installed v3.2", status)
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
        # Install into a separate temp project to obtain identical bytes, then place one manually.
        donor = self.root / "donor"
        donor.mkdir()
        command(self.cli, "install", donor, "APPLY\n")
        path = FILES[-1]
        (self.skills / path).parent.mkdir()
        shutil.copyfile(donor / ".opencode/skills" / path, self.skills / path)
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

    def test_hardlinked_file(self):
        self.cmd("install", "APPLY\n")
        os.link(self.skills / FILES[0], self.root / "external.md")
        before = snapshot(self.root)
        self.cmd("uninstall", "APPLY\n", ok=False)
        self.assertEqual(snapshot(self.root), before)

    def test_prior_release_update_and_rollback(self):
        self.cmd("install", "APPLY\n")
        path = self.receipt()
        data = json.loads(path.read_bytes())
        prior_manifest = "fa6b262849de7b8e42c20e8eccaa244b56788ecb4601e860757def2abb58f598"
        data["current"]["manifest"] = prior_manifest
        for role, item, relative in zip(ROLES, data["current"]["files"], FILES):
            old = (
                f"---\nname: modelrelay-{role}\ndescription: prior\n---\n\n"
                f"ModelRelay v3.1 | Active role: {role.title()}\n"
            ).encode("utf-8")
            item["text"] = old.decode("utf-8")
            item["sha256"] = hashlib.sha256(old).hexdigest()
            (self.skills / relative).write_bytes(old)
        path.write_bytes(json.dumps(data).encode("utf-8"))
        previous = snapshot(self.skills)

        self.assertIn("stale", self.cmd("plan"))
        self.assertIn(f"Installed v3.1  {prior_manifest}", self.cmd("status"))
        self.cmd("install", "APPLY\n", ok=False)
        self.cmd("update", "\n", ok=False)
        self.assertEqual(snapshot(self.skills), previous)

        self.cmd("update", "APPLY\n")
        self.check_installed()
        self.assertIn("Installed v3.2", self.cmd("status"))

        # Corrupt backup hash must block rollback.
        saved = path.read_bytes()
        corrupted = json.loads(saved)
        corrupted["previous"]["files"][0]["text"] += " tampered"
        path.write_bytes(json.dumps(corrupted).encode("utf-8"))
        baseline = snapshot(self.root)
        self.cmd("rollback", "APPLY\n", ok=False)
        self.assertEqual(snapshot(self.root), baseline)

        # Valid receipt rolls back cleanly to exact prior bytes, and second rollback refuses.
        path.write_bytes(saved)
        rb = self.cmd("rollback", "APPLY\n")
        self.assertIn(f"Installed v3.1  {prior_manifest}", rb)
        self.assertEqual(snapshot(self.skills), previous)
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

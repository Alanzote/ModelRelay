"""Black-box v3.3 pluggable skill management checks, isolated from installed applications."""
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

OPENCODE_MANIFEST = Path("plugins/opencode-provider/plugin.json")
OPENCODE_EXE = Path("local/opencode-provider-build/debug/opencode-provider.exe")
T3_MANIFEST = Path("plugins/t3-opencode-binding/plugin.json")
T3_EXE = Path("local/t3-binding-build/debug/t3-opencode-binding.exe")


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def stage_plugin(plugins_root: Path, plugin_id: str, manifest_src: Path, exe_src: Path) -> dict:
    dest = plugins_root / plugin_id
    dest.mkdir(parents=True, exist_ok=True)
    manifest_dst = dest / "plugin.json"
    shutil.copyfile(manifest_src, manifest_dst)
    spec = json.loads(manifest_dst.read_bytes())
    exe_dst = dest / spec["executable"]
    shutil.copyfile(exe_src, exe_dst)
    return {
        "kind": spec["kind"],
        "manifest_sha256": sha256_file(manifest_dst),
        "executable_sha256": sha256_file(exe_dst),
    }


def package(directory, binary=Path("target/debug/modelrelay.exe")):
    directory = Path(directory)
    directory.mkdir(parents=True, exist_ok=True)
    cli = directory / "modelrelay.exe"
    shutil.copyfile(binary, cli)
    plugins_root = directory / "plugins"
    pins = {
        "schema": 1,
        "plugins": {
            "opencode": stage_plugin(plugins_root, "opencode", OPENCODE_MANIFEST, OPENCODE_EXE),
            "t3-opencode": stage_plugin(plugins_root, "t3-opencode", T3_MANIFEST, T3_EXE),
        },
    }
    (plugins_root / "pins.json").write_text(json.dumps(pins, indent=2), encoding="utf-8")
    return cli


def command(cli, action, project, answer="", ok=True, implicit=False, binding="t3-opencode", provider=None):
    args = [cli, "skills", action]
    if not implicit:
        args.append(project)
    if binding is not None:
        args.extend(["--binding", binding])
    if provider is not None:
        args.extend(["--provider", provider])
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

    def receipt(self):
        path, = (self.cli.parent / "skill-state").glob("*/receipt.json")
        return path

    def check_installed(self):
        data = json.loads(self.receipt().read_bytes())
        current = data["current"]
        self.assertEqual(current["binding"], "t3-opencode")
        self.assertEqual(current["provider"], "opencode")
        self.assertEqual(current["skills_dir"], ".opencode/skills")
        for path, item in zip(FILES, current["files"]):
            raw = (self.skills / path).read_bytes()
            self.assertEqual(hashlib.sha256(raw).hexdigest(), item["sha256"])
        self.assertFalse((self.skills / "manifest.json").exists())
        self.assertEqual(self.other.read_bytes(), b"private unrelated skill")

    def test_v33_mcp_skills_binding_clauses_and_receipt(self):
        self.cmd("install", "APPLY\n")
        self.check_installed()
        architect, coordinator, developer = [
            (self.skills / f).read_text(encoding="utf8") for f in FILES
        ]
        coord_sha = hashlib.sha256(coordinator.encode("utf-8")).hexdigest()
        dev_sha = hashlib.sha256(developer.encode("utf-8")).hexdigest()
        self.assertIn(coord_sha, architect)
        self.assertIn(dev_sha, architect)
        for clause in (
            "ModelRelay v3.3 | Active role: Architect | Binding: t3-opencode",
            "READY Architect v3.3",
            "ZERO tool calls after `delegate_task`",
            "orchestrator_capabilities",
            "mr_status",
            "mr_plan",
            "mr_activate_wave",
            "mr_review",
            "mr_close",
            "accept_settled",
            "undeclared_ignored_dirs",
            "never dispatch parallel direct research leaves",
            "never run `skill` and hash in parallel",
            "MCP role boundaries",
            "### Recovery paths",
            "Lost one-use permit on a submitted assignment",
            "NO separate `modelrelay/coordinator` route",
        ):
            self.assertIn(clause, architect)
        for clause in (
            "ModelRelay v3.3 | Active role: Coordinator | Binding: t3-opencode",
            "never run `skill` and hash in parallel",
            "ZERO tool calls after `delegate_task`",
            "mr_status",
            "mr_activate_wave",
            "mr_settle",
            "mr_close",
            "MCP role boundaries",
            "### Coordinator escalations and recovery",
            "architect_approval",
        ):
            self.assertIn(clause, coordinator)
        for clause in (
            "ModelRelay v3.3 | Active role: Developer | Binding: t3-opencode",
            "never run `skill` and hash in parallel",
            "mr_status",
            "mr_submit",
            "MCP role boundaries",
            "Recovery and stopping rules",
            "correct_submission",
            "Write large outputs to external scratch",
        ):
            self.assertIn(clause, developer)
        # Developer must never receive dispatcher instructions or PowerShell AG boilerplate.
        for forbidden in ("delegate_task", "orchestrator_capabilities", "--permit-file", "AG help"):
            self.assertNotIn(forbidden, developer)

    def test_plan_decline_and_default_project(self):
        before = snapshot(self.root)
        preview = self.cmd("plan", implicit=True)
        for role in ROLES:
            self.assertIn("modelrelay-" + role, preview)
        self.assertIn("Available release v3.3 (t3-opencode)", preview)
        for answer in ("", "yes\n", "APPLY extra\n"):
            self.cmd("install", answer, ok=False)
        self.assertEqual(snapshot(self.root), before)
        self.cmd("install", "APPLY\n", implicit=True)
        self.check_installed()
        # status works even when --binding is omitted (reads binding from receipt).
        status = self.cmd("status", binding=None)
        self.assertIn("Installed v3.3 (t3-opencode)", status)
        before = snapshot(self.root)
        for action in ("install", "update", "plan", "status"):
            self.cmd(action)
        self.assertEqual(snapshot(self.root), before)

    def test_uninstall_and_rollback(self):
        self.cmd("install", "APPLY\n")
        self.cmd("uninstall", "APPLY\n", binding=None)
        self.assertEqual(list(self.skills.iterdir()), [self.other.parent])
        self.cmd("rollback", "APPLY\n", binding=None)
        self.check_installed()

    def test_rollback_install_and_preserve_unrelated_changes(self):
        self.cmd("install", "APPLY\n")
        self.other.write_bytes(b"changed after install")
        self.cmd("rollback", "APPLY\n", binding=None)
        self.assertEqual(list(self.skills.iterdir()), [self.other.parent])
        self.assertEqual(self.other.read_bytes(), b"changed after install")

    def test_never_adopt_identical_files(self):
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

    def test_legacy_v32_receipt_upgrade_and_rollback(self):
        self.cmd("install", "APPLY\n")
        path = self.receipt()
        data = json.loads(path.read_bytes())
        prior_manifest = "fa6b262849de7b8e42c20e8eccaa244b56788ecb4601e860757def2abb58f598"
        # Simulate a legacy v3.2 receipt with NO binding/provider/skills_dir metadata.
        data["current"] = {
            "manifest": prior_manifest,
            "files": [],
        }
        for role, relative in zip(ROLES, FILES):
            old = (
                f"---\nname: modelrelay-{role}\ndescription: prior\n---\n\n"
                f"ModelRelay v3.2 | Active role: {role.title()}\n"
            ).encode("utf-8")
            data["current"]["files"].append({
                "text": old.decode("utf-8"),
                "sha256": hashlib.sha256(old).hexdigest(),
            })
            (self.skills / relative).write_bytes(old)
        path.write_bytes(json.dumps(data).encode("utf-8"))
        previous = snapshot(self.skills)

        self.assertIn("stale", self.cmd("plan"))
        self.assertIn(f"Installed v3.2 (legacy)  {prior_manifest}", self.cmd("status"))
        self.cmd("install", "APPLY\n", ok=False)
        self.cmd("update", "\n", ok=False)
        self.assertEqual(snapshot(self.skills), previous)

        self.cmd("update", "APPLY\n")
        self.check_installed()
        self.assertIn("Installed v3.3 (t3-opencode)", self.cmd("status"))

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
        self.assertIn(f"Installed v3.2 (legacy)  {prior_manifest}", rb)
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
        with subprocess.Popen([self.cli, "skills", "uninstall", self.project, "--binding", "t3-opencode"],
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

    def test_unpinned_or_tampered_binding_plugin_refused(self):
        before = snapshot(self.project)
        self.cmd("install", "APPLY\n", binding="unknown-binding", ok=False)
        self.assertEqual(snapshot(self.project), before)

        # Tamper with binding executable hash in pins.json -> must fail closed.
        pins_path = self.cli.parent / "plugins/pins.json"
        pins = json.loads(pins_path.read_bytes())
        pins["plugins"]["t3-opencode"]["executable_sha256"] = "0" * 64
        pins_path.write_text(json.dumps(pins), encoding="utf-8")
        self.cmd("install", "APPLY\n", binding="t3-opencode", ok=False)
        self.assertEqual(snapshot(self.project), before)


if __name__ == "__main__":
    unittest.main()

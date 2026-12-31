"""Black-box pluggable skill & integration management checks, isolated from installed applications."""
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

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from _platform import IS_WINDOWS, cli_bin, exe_name, plugin_bin, stage_manifest, workspace_version

WS_VER = workspace_version()

ROLES = ("architect", "coordinator", "developer")
FILES = tuple(Path("modelrelay-" + role) / "SKILL.md" for role in ROLES)

OPENCODE_MANIFEST = Path("plugins/opencode-provider/plugin.json")
OPENCODE_EXE = plugin_bin("local/opencode-provider-build", "opencode-provider")
T3_MANIFEST = Path("plugins/t3-code/plugin.json")
T3_EXE = plugin_bin("local/t3-code-build", "t3-code")


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def stage_plugin(plugins_root: Path, plugin_id: str, manifest_src: Path, exe_src: Path) -> dict:
    dest = plugins_root / plugin_id
    dest.mkdir(parents=True, exist_ok=True)
    manifest_dst = dest / "plugin.json"
    stage_manifest(manifest_src, manifest_dst)
    spec = json.loads(manifest_dst.read_bytes())
    exe_dst = dest / exe_name(spec["executable"])
    shutil.copyfile(exe_src, exe_dst)
    return {
        "kind": spec["kind"],
        "manifest_sha256": sha256_file(manifest_dst),
        "executable_sha256": sha256_file(exe_dst),
    }


def package(directory, binary=None):
    if binary is None:
        binary = cli_bin()
    directory = Path(directory)
    directory.mkdir(parents=True, exist_ok=True)
    cli = directory / exe_name("modelrelay")
    shutil.copyfile(binary, cli)
    plugins_root = directory / "plugins"
    pins = {
        "schema": 1,
        "plugins": {
            "opencode": stage_plugin(plugins_root, "opencode", OPENCODE_MANIFEST, OPENCODE_EXE),
            "t3-code": stage_plugin(plugins_root, "t3-code", T3_MANIFEST, T3_EXE),
        },
    }
    (plugins_root / "pins.json").write_text(json.dumps(pins, indent=2), encoding="utf-8")
    return cli


def command(cli, action, project, answer="", ok=True, implicit=False, binding="t3-code", provider=None, env=None):
    args = [cli, "skills", action]
    if not implicit:
        args.append(project)
    if binding is not None:
        args.extend(["--binding", binding])
    if provider is not None:
        args.extend(["--provider", provider])
    result = subprocess.run(args, input=answer, capture_output=True, text=True,
                            cwd=project if implicit else cli.parent, env=env, timeout=10)
    output = result.stdout + result.stderr
    if (result.returncode == 0) != ok:
        raise AssertionError((action, result.returncode, output[-400:]))
    return output


def snapshot(root):
    return {p.relative_to(root): None if p.is_dir() else p.read_bytes() for p in root.rglob("*")}


class PreservationRecipe(unittest.TestCase):
    """Exercise the documented Git commands in isolation, without an agent."""

    def test_failed_investigation_and_stash_recovery(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp) / "project"
            repo.mkdir()

            def git(*args, check=True):
                return subprocess.run(
                    ["git", *args], cwd=repo, capture_output=True, check=check, timeout=30
                )

            def snapshot():
                return (
                    git("ls-files", "--stage").stdout,
                    git("status", "--porcelain=v1", "--untracked-files=all").stdout,
                    {p.name: p.read_bytes() for p in repo.iterdir() if p.is_file()},
                )

            git("init")
            git("config", "user.name", "Fixture")
            git("config", "user.email", "fixture@example.invalid")
            git("config", "core.autocrlf", "false")
            git("config", "commit.gpgsign", "false")
            files = [repo / f"source-{i}" for i in range(150)]
            for path in files:
                path.write_bytes(b"baseline\n")
            git("add", ".")
            git("commit", "-m", "baseline")
            files[0].write_bytes(b"earlier edit\n")
            git("stash", "push", "-m", "existing")
            prior = git("rev-parse", "--verify", "refs/stash").stdout.strip()

            for path in files:
                path.write_bytes(b"edited\n")
            git("add", files[0].name)
            files[0].write_bytes(b"partially staged\n")
            files[-1].unlink()
            (repo / "new").write_bytes(b"untracked\n")
            before = snapshot()
            baseline = Path(tmp) / "baseline"
            git("worktree", "add", "--detach", str(baseline), "HEAD")
            self.assertEqual((baseline / files[0].name).read_bytes(), b"baseline\n")
            (baseline / files[0].name).write_bytes(b"test output\n")
            self.assertEqual(snapshot(), before)

            stash = ("stash", "push", "--include-untracked", "-m", "modelrelay-preserve-fixture")
            lock = repo / ".git" / "index.lock"
            lock.touch(exist_ok=False)
            self.assertNotEqual(git(*stash, check=False).returncode, 0)
            lock.unlink()
            self.assertEqual(git("rev-parse", "refs/stash").stdout.strip(), prior)
            self.assertEqual(snapshot(), before)

            git(*stash)
            oid = git("rev-parse", "--verify", "refs/stash").stdout.decode().strip()
            self.assertNotEqual(oid.encode(), prior)
            self.assertEqual(git("rev-parse", oid + "^1").stdout, git("rev-parse", "HEAD").stdout)
            self.assertEqual(git("show", oid + "^2:source-0").stdout, b"edited\n")
            self.assertEqual(git("show", oid + "^3:new").stdout, b"untracked\n")
            self.assertEqual(snapshot()[1], b"")
            git("stash", "apply", "--index", oid)
            self.assertEqual(snapshot(), before)
            self.assertEqual(git("stash", "list", "--format=%H").stdout.splitlines(),
                             [oid.encode(), prior])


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
        self.assertEqual(current["binding"], "t3-code")
        self.assertEqual(current["provider"], "opencode")
        self.assertEqual(current["skills_dir"], ".opencode/skills")
        for path, item in zip(FILES, current["files"]):
            raw = (self.skills / path).read_bytes()
            self.assertEqual(hashlib.sha256(raw).hexdigest(), item["sha256"])
        self.assertFalse((self.skills / "manifest.json").exists())
        self.assertEqual(self.other.read_bytes(), b"private unrelated skill")

    def test_opt_in_operator_skill(self):
        directory = self.root / "global"
        env = dict(os.environ, MODELRELAY_GLOBAL_SKILLS_DIR=str(directory))
        def operator(action, ok=True):
            result = subprocess.run([self.cli, "skills", action, "--global", "--benchmark"],
                                    input="APPLY\n", capture_output=True, text=True, env=env, timeout=15)
            self.assertEqual(result.returncode == 0, ok, result.stdout + result.stderr)
            return result.stdout
        project_before = snapshot(self.project)
        operator("plan")
        self.assertFalse(directory.exists())
        operator("install")
        skill = directory / "modelrelay-benchmark/SKILL.md"
        self.assertIn(sha256_file(skill), operator("status"))
        original = skill.read_bytes()
        operator("update")
        operator("uninstall")
        self.assertFalse(skill.exists())
        operator("rollback")
        self.assertEqual(skill.read_bytes(), original)
        skill.write_bytes(b"edited")
        operator("uninstall", False)
        self.assertEqual(snapshot(self.project), project_before)
        command(self.cli, "install", self.project, "APPLY\n")
        extra = self.skills / "modelrelay-benchmark/SKILL.md"
        self.assertFalse(extra.exists())
        subprocess.run([self.cli, "skills", "update", self.project, "--include-benchmark"],
                       check=True, input="APPLY\n", capture_output=True, text=True, timeout=15)
        self.assertEqual(extra.read_bytes(), original)
        command(self.cli, "rollback", self.project, "APPLY\n")
        self.assertFalse(extra.exists())

    def test_v34_mcp_skills_binding_clauses_and_receipt(self):
        self.cmd("install", "APPLY\n")
        self.check_installed()
        architect, coordinator, developer = [
            (self.skills / f).read_text(encoding="utf8") for f in FILES
        ]
        coord_sha = hashlib.sha256(coordinator.encode("utf-8")).hexdigest()
        dev_sha = hashlib.sha256(developer.encode("utf-8")).hexdigest()
        self.assertIn(coord_sha, architect)
        self.assertIn(dev_sha, architect)
        for text in (architect, coordinator, developer):
            self.assertIn("Never discard local changes", text)
            self.assertIn(".opencode/skills/modelrelay-ROLE/SKILL.md", text)
            self.assertNotIn("{{skills_dir}}", text)
            self.assertNotIn("{{version}}", text)
        for clause in (
            f"ModelRelay {WS_VER} | Active role: Architect | Binding: t3-code",
            f"READY Architect {WS_VER}",
            "ZERO tool calls after `delegate_task`",
            "orchestrator_capabilities",
            "mr_status",
            "mr_plan",
            "mr_plan.workflow",
            "mr_status.researchRouting",
            "mr_activate_wave",
            "mr_review",
            "mr_close",
            "accept_settled",
            "amend_scope",
            "resume_developer",
            "undeclared_ignored_dirs",
            "never dispatch parallel direct research leaves",
            "never run `skill` and hash in parallel",
            "MCP role boundaries",
            "### Recovery paths",
            "Never revert edits to diagnose failing tests",
            "separate disposable detached worktree",
            "If another writer may be active, stop before stashing",
            "git stash push --include-untracked",
            "git rev-parse --verify refs/stash",
            "OID distinct from the prior one",
            "Verify clean status again",
            "If any check fails, stop",
            "git stash apply --index <stash-oid>",
            "Never automatically pop, drop or clear stashes",
            "Abandonment never authorizes cleanup",
            "Lost one-use permit on a submitted assignment",
            "NO separate `modelrelay/coordinator` route",
        ):
            self.assertIn(clause, architect)
        self.assertNotIn("reset the working tree cleanly", architect)
        for clause in (
            f"ModelRelay {WS_VER} | Active role: Coordinator | Binding: t3-code",
            "never run `skill` and hash in parallel",
            "ZERO tool calls after `delegate_task`",
            "mr_status",
            "mr_activate_wave",
            "mr_activate_wave.assignments[].dispatch",
            "replace_pre_ready",
            "mr_settle",
            "mr_close",
            "MCP role boundaries",
            "### Coordinator escalations and recovery",
            "architect_approval",
        ):
            self.assertIn(clause, coordinator)
        for clause in (
            f"ModelRelay {WS_VER} | Active role: Developer | Binding: t3-code",
            "never run `skill` and hash in parallel",
            "mr_status",
            "mr_submit",
            "sync_worktree",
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
        self.assertIn(f"Available release {WS_VER} (t3-code)", preview)
        for answer in ("", "yes\n", "APPLY extra\n"):
            self.cmd("install", answer, ok=False)
        self.assertEqual(snapshot(self.root), before)
        self.cmd("install", "APPLY\n", implicit=True)
        self.check_installed()
        # status works even when --binding is omitted (reads binding from receipt).
        status = self.cmd("status", binding=None)
        self.assertIn(f"Installed {WS_VER} (t3-code)", status)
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
        self.assertIn(f"Installed {WS_VER} (t3-code)", self.cmd("status"))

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
        with subprocess.Popen([self.cli, "skills", "uninstall", self.project, "--binding", "t3-code"],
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
        if IS_WINDOWS:
            subprocess.run(["powershell.exe", "-NoProfile", "-Command",
                            "New-Item -ItemType Junction -Path $env:LINK_PATH "
                            "-Target $env:LINK_TARGET -ErrorAction Stop | Out-Null"],
                           env=dict(os.environ, LINK_PATH=str(link), LINK_TARGET=str(target)),
                           check=True, timeout=10)
        else:
            os.symlink(target, link, target_is_directory=True)
        try:
            self.cmd("install", "APPLY\n", ok=False)
            self.assertFalse(list(target.iterdir()))
            self.assertFalse((self.skills / FILES[0]).exists())
        finally:
            if IS_WINDOWS:
                link.rmdir()
            else:
                link.unlink()

    def test_unpinned_or_tampered_binding_plugin_refused(self):
        before = snapshot(self.project)
        self.cmd("install", "APPLY\n", binding="unknown-binding", ok=False)
        self.assertEqual(snapshot(self.project), before)

        # Tamper with binding executable hash in pins.json -> must fail closed.
        pins_path = self.cli.parent / "plugins/pins.json"
        pins = json.loads(pins_path.read_bytes())
        pins["plugins"]["t3-code"]["executable_sha256"] = "0" * 64
        pins_path.write_text(json.dumps(pins), encoding="utf-8")
        self.cmd("install", "APPLY\n", binding="t3-code", ok=False)
        self.assertEqual(snapshot(self.project), before)

    def test_v33_t3_opencode_receipt_upgrades_to_v34_t3_code_and_rolls_back(self):
        self.cmd("install", "APPLY\n")
        path = self.receipt()
        data = json.loads(path.read_bytes())
        prior_manifest = "1111111111111111111111111111111111111111111111111111111111111111"
        data["current"] = {
            "manifest": prior_manifest,
            "binding": "t3-opencode",
            "provider": "opencode",
            "skills_dir": ".opencode/skills",
            "files": [],
        }
        for role, relative in zip(ROLES, FILES):
            old = (
                f"---\nname: modelrelay-{role}\ndescription: v33\n---\n\n"
                f"ModelRelay v3.3 | Active role: {role.title()} | Binding: t3-opencode\n"
            ).encode("utf-8")
            data["current"]["files"].append({
                "text": old.decode("utf-8"),
                "sha256": hashlib.sha256(old).hexdigest(),
            })
            (self.skills / relative).write_bytes(old)
        path.write_bytes(json.dumps(data).encode("utf-8"))
        previous = snapshot(self.skills)

        self.assertIn("stale", self.cmd("plan", binding="t3-code"))
        self.cmd("update", "APPLY\n", binding="t3-code")
        self.check_installed()
        self.assertIn(f"Installed {WS_VER} (t3-code)", self.cmd("status"))

        rb = self.cmd("rollback", "APPLY\n", binding=None)
        self.assertIn(f"Installed v3.3 (t3-opencode)  {prior_manifest}", rb)
        self.assertEqual(snapshot(self.skills), previous)

    def test_active_batch_guard_blocks_writes_and_allows_plan_status(self):
        repo = self.root / "git_proj"
        repo.mkdir()
        subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
        (repo / "src.txt").write_text("v0\n", encoding="utf-8")
        subprocess.run(["git", "add", "."], cwd=repo, check=True)
        subprocess.run(
            ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "init"],
            cwd=repo,
            check=True,
        )
        head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip()
        agent_home = self.root / "agent-home"
        env = dict(os.environ, MODELRELAY_AGENT_HOME=str(agent_home))

        # Start an active (unclosed) batch via `modelrelay mcp` mr_plan.
        plan = {
            "schema": 1,
            "batch": "BG1",
            "baseline": head,
            "protected": [],
            "tasks": [{
                "id": "T1",
                "objective": "Modify src.txt",
                "operations": [{"path": "src.txt", "op": "modify"}],
                "needs": ["src.txt"],
                "checks": ["unit"],
                "deliverables": ["code"],
                "dependencies": [],
                "workspaces": [],
            }],
        }
        with subprocess.Popen(
            [self.cli, "mcp"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            cwd=repo,
            env=env,
        ) as mcp:
            def rpc(msg):
                mcp.stdin.write((json.dumps(msg) + "\n").encode("utf-8"))
                mcp.stdin.flush()
                return json.loads(mcp.stdout.readline().decode("utf-8"))

            try:
                rpc({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"roots": [{"uri": repo.as_uri()}]}})
                res = rpc({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "mr_plan", "arguments": {"plan": plan}}})
                self.assertFalse(res["result"]["isError"], res)
            finally:
                mcp.stdin.close()
                mcp.wait(timeout=10)

        # Read-only plan & status succeed and warn about active batch BG1.
        plan_out = command(self.cli, "plan", repo, env=env)
        self.assertIn("WARNING: active batch BG1", plan_out)
        status_out = command(self.cli, "status", repo, env=env)
        self.assertIn("WARNING: active batch BG1", status_out)

        # Write action fails closed before confirmation with zero mutations.
        before = snapshot(repo)
        blocked_out = command(self.cli, "install", repo, "APPLY\n", ok=False, env=env)
        self.assertIn("active batch 'BG1'", blocked_out)
        self.assertEqual(snapshot(repo), before)

        # Close batch (block + abandon) -> skills install succeeds!
        with subprocess.Popen(
            [self.cli, "mcp"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            cwd=repo,
            env=env,
        ) as mcp2:
            def rpc2(msg):
                mcp2.stdin.write((json.dumps(msg) + "\n").encode("utf-8"))
                mcp2.stdin.flush()
                return json.loads(mcp2.stdout.readline().decode("utf-8"))

            try:
                rpc2({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"roots": [{"uri": repo.as_uri()}]}})
                rpc2({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "mr_close", "arguments": {"action": "block", "batch": "BG1", "reason": "stop"}}})
                res = rpc2({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "mr_close", "arguments": {"action": "abandon", "batch": "BG1", "native_settled": True, "reason": "done"}}})
                self.assertFalse(res["result"]["isError"], res)
            finally:
                mcp2.stdin.close()
                mcp2.wait(timeout=10)

        command(self.cli, "install", repo, "APPLY\n", env=env)
        self.assertTrue((repo / ".opencode/skills/modelrelay-architect/SKILL.md").is_file())

        # Corrupt current.json in batch store -> blocks uninstall fail-closed!
        current_path, = agent_home.glob("*/current.json")
        current_path.write_text("corrupt-json", encoding="utf-8")
        before_corrupt = snapshot(repo)
        corrupt_out = command(self.cli, "uninstall", repo, "APPLY\n", ok=False, env=env)
        self.assertIn("unverified or corrupt batch store", corrupt_out)
        self.assertEqual(snapshot(repo), before_corrupt)

    def test_integration_alias_guided_manual_and_duplicate_mcp_advisory(self):
        # 1. `modelrelay integration plan t3-code` auto-scopes default `all` -> `mcp`,
        # renders GuidedManual read-only with zero provider-state writes.
        res = subprocess.run(
            [self.cli, "integration", "plan", "t3-code"],
            capture_output=True,
            text=True,
            timeout=10,
        )
        self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
        self.assertIn("guided_manual", res.stdout)
        self.assertIn("mcpServers", res.stdout)
        self.assertFalse((self.cli.parent / "provider-state").exists())

        # 2. GuidedManual write action refuses cleanly.
        refused = subprocess.run(
            [self.cli, "integration", "install", "t3-code"],
            input="APPLY\n",
            capture_output=True,
            text=True,
            timeout=10,
        )
        self.assertNotEqual(refused.returncode, 0)
        self.assertIn("guided manual", (refused.stdout + refused.stderr).lower())

        # 3. `opencode` targeting `mcp` while `t3-code` platform is pinned emits duplicate-MCP advisory.
        cfg = self.root / "oc_advisory.json"
        adv = subprocess.run(
            [self.cli, "provider", "plan", "opencode", "--target", "mcp", "--config", str(cfg)],
            capture_output=True,
            text=True,
            timeout=10,
        )
        self.assertEqual(adv.returncode, 0, adv.stdout + adv.stderr)
        self.assertIn("Advisory", adv.stdout)
        self.assertIn("t3-code", adv.stdout)
        self.assertIn("--target provider", adv.stdout)

        # 4. Explicit `--target provider` on `t3-code` (lacks `provider` capability) refuses fail-closed.
        no_prov = subprocess.run(
            [self.cli, "integration", "plan", "t3-code", "--target", "provider"],
            capture_output=True,
            text=True,
            timeout=10,
        )
        self.assertNotEqual(no_prov.returncode, 0)


if __name__ == "__main__":
    unittest.main()

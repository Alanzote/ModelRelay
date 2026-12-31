"""Independent offline acceptance tests for ModelRelay MCP, backend packaging, provider, and skill plugins:
1. Unified modelrelay.exe: typed `modelrelay mcp` stdio JSON-RPC 2.0 server (completely replacing legacy `modelrelay-agent` CLI).
2. LM Studio backend plugin reorganization (`lmstudio-backend`, `lmstudio-observer`, `lmstudio-fixture`, capability `lifecycle`).
3. Dedicated OpenCode `provider` plugin (provider fragment + MCP server registration + `.opencode/skills`, transactional safety).
4. Pluggable skill bindings (`--binding`) & platform-agnostic core (proven with synthetic custom provider + binding plugins).
"""
from http.server import BaseHTTPRequestHandler, HTTPServer
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest

import skills_cli

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from _platform import IS_WINDOWS, cli_bin, exe_name, plugin_bin, workspace_version

WS_VER = workspace_version()

CLI = cli_bin().resolve()
OPENCODE_EXE = (
    Path(os.environ.get("APPDATA", "")) / "npm/node_modules/@opencode/cli/bin/opencode.exe"
    if IS_WINDOWS
    else Path(shutil.which("opencode") or "")
)
LM_BACKEND = plugin_bin("local/lmstudio-plugin", "lmstudio-backend").resolve()
LM_OBSERVER = plugin_bin("local/lmstudio-plugin", "lmstudio-observer").resolve()
LM_FIXTURE = plugin_bin("local/lmstudio-plugin", "lmstudio-fixture", example=True).resolve()
TEST_SKILL_HASH = "a" * 64


def init_repo(path: Path) -> str:
    path.mkdir(parents=True, exist_ok=True)
    subprocess.run(["git", "init", "-q"], cwd=path, check=True)
    (path / ".gitignore").write_text("build/\nignored-dir/\n", encoding="utf-8")
    (path / "src.txt").write_text("v0\n", encoding="utf-8")
    (path / "protected.txt").write_text("keep\n", encoding="utf-8")
    subprocess.run(["git", "add", "."], cwd=path, check=True)
    subprocess.run(
        ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "init"],
        cwd=path,
        check=True,
    )
    return subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=path, text=True).strip()


def make_plan(batch: str, head: str, tasks: list) -> dict:
    return {
        "schema": 1,
        "batch": batch,
        "baseline": head,
        "protected": ["protected.txt"],
        "tasks": tasks,
    }


def writer_task(tid: str, path: str = "src.txt", op: str = "modify", deps=None) -> dict:
    return {
        "id": tid,
        "objective": f"Update {path}",
        "operations": [{"path": path, "op": op}],
        "needs": [path],
        "checks": ["unit"],
        "deliverables": ["code"],
        "dependencies": deps or [],
        "workspaces": [{"path": "build", "kind": "generated", "ops": ["create", "modify", "delete"]}],
    }


def reader_task(tid: str, deps=None) -> dict:
    return {
        "id": tid,
        "readOnly": True,
        "objective": f"Analyze {tid}",
        "operations": [],
        "needs": [],
        "checks": ["inspect"],
        "deliverables": ["report"],
        "dependencies": deps or [],
        "workspaces": [],
    }


class McpClient:
    """Strict black-box MCP JSON-RPC 2.0 stdio client (newline or Content-Length framing)."""

    def __init__(self, cli: Path, env: dict, cwd: Path, role=None, relay_url=None, content_length=False):
        args = [str(cli), "mcp"]
        if role:
            args.extend(["--role", role])
        if relay_url:
            args.extend(["--relay-url", relay_url])
        self.content_length = content_length
        self.next_id = 1
        self.proc = subprocess.Popen(
            args,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            cwd=cwd,
            env=env,
        )

    def _send_raw(self, payload: dict):
        data = json.dumps(payload).encode("utf-8")
        if self.content_length:
            header = f"Content-Length: {len(data)}\r\n\r\n".encode("ascii")
            self.proc.stdin.write(header + data)
        else:
            self.proc.stdin.write(data + b"\n")
        self.proc.stdin.flush()

    def _recv_raw(self) -> dict:
        if self.content_length:
            length = None
            while True:
                line = self.proc.stdout.readline()
                if not line:
                    raise EOFError("MCP server closed stdout")
                stripped = line.strip()
                if not stripped:
                    break
                if stripped.lower().startswith(b"content-length:"):
                    length = int(stripped.split(b":", 1)[1].strip())
            assert length is not None, "missing Content-Length header"
            body = self.proc.stdout.read(length)
            return json.loads(body.decode("utf-8"))
        line = self.proc.stdout.readline()
        if not line:
            raise EOFError("MCP server closed stdout")
        return json.loads(line.decode("utf-8"))

    def request(self, method: str, params=None) -> dict:
        rid = self.next_id
        self.next_id += 1
        msg = {"jsonrpc": "2.0", "id": rid, "method": method}
        if params is not None:
            msg["params"] = params
        self._send_raw(msg)
        resp = self._recv_raw()
        assert resp.get("jsonrpc") == "2.0" and resp.get("id") == rid, resp
        return resp

    def notify(self, method: str, params=None):
        msg = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            msg["params"] = params
        self._send_raw(msg)

    def call_tool(self, name: str, arguments: dict) -> tuple[dict, bool]:
        resp = self.request("tools/call", {"name": name, "arguments": arguments})
        assert "result" in resp, resp
        res = resp["result"]
        structured = res["structuredContent"]
        text_obj = json.loads(res["content"][0]["text"])
        assert structured == text_obj
        return structured, bool(res["isError"])

    def close(self) -> bytes:
        if getattr(self, "_closed", False):
            return b""
        self._closed = True
        try:
            self.proc.stdin.close()
        except Exception:
            pass
        _, stderr = self.proc.communicate(timeout=10)
        assert self.proc.returncode == 0, stderr
        return stderr


def start_capacity_server(max_parallel: int = 2):
    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            if self.path != "/status":
                self.send_response(404)
                self.end_headers()
                return
            body = json.dumps({
                "blocked": False,
                "draining": False,
                "capacity": {
                    "max_resident_profiles": 1,
                    "routes": {
                        "architect": {
                            "profile": "architect",
                            "context": 524288,
                            "max_parallel": 1,
                            "unified_kv_cache": False,
                            "switch_grace_ms": 2000,
                            "output_cap": 32768,
                        },
                        "developer": {
                            "profile": "developer",
                            "context": 131072,
                            "max_parallel": max_parallel,
                            "unified_kv_cache": max_parallel > 1,
                            "switch_grace_ms": 1500,
                            "output_cap": 16384,
                        },
                    },
                },
            }).encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    srv = HTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=srv.serve_forever, daemon=True)
    thread.start()
    return srv, f"http://127.0.0.1:{srv.server_address[1]}"


class Pillar1McpAndAgentFallback(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(dir="local")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.repo = self.root / "repo_a"
        self.head = init_repo(self.repo)
        self.env = dict(os.environ, MODELRELAY_AGENT_HOME=str(self.root / "agent-home"))

    def test_mcp_full_lifecycle_newline_and_content_length_framing(self):
        for use_cl in (False, True):
            with self.subTest(content_length=use_cl):
                repo = self.root / f"repo_cl_{int(use_cl)}"
                head = init_repo(repo)
                (repo / "ignored-dir").mkdir()
                (repo / "ignored-dir/tmp.obj").write_text("x", encoding="utf-8")
                mcp = McpClient(CLI, self.env, repo, content_length=use_cl)
                try:
                    init = mcp.request("initialize", {"roots": [{"uri": repo.as_uri()}]})
                    self.assertEqual(init["result"]["serverInfo"]["name"], "modelrelay")
                    self.assertTrue(
                        init["result"]["serverInfo"]["version"].startswith(WS_VER),
                        init["result"]["serverInfo"]["version"],
                    )
                    mcp.notify("notifications/initialized")
                    self.assertEqual(mcp.request("ping")["result"], {})

                    tools = mcp.request("tools/list")["result"]["tools"]
                    self.assertEqual(
                        [t["name"] for t in tools],
                        [
                            "mr_status",
                            "mr_plan",
                            "mr_activate_wave",
                            "mr_submit",
                            "mr_settle",
                            "mr_review",
                            "mr_close",
                        ],
                    )

                    # 1. mr_status (empty store + loopback capacity failing closed to 1 + roleRoutes)
                    st, is_err = mcp.call_tool("mr_status", {"relay_url": "http://127.0.0.1:1"})
                    self.assertFalse(is_err)
                    self.assertEqual(st["state"], "none")
                    self.assertEqual(st["capacity"]["verified"], False)
                    self.assertEqual(st["capacity"]["maxConcurrentInference"], 1)
                    self.assertEqual(st["capacity"]["maxConcurrentWriters"], 1)
                    self.assertNotIn("roleRoutes", st["capacity"])
                    self.assertEqual(st["roleRoutes"]["coordinator"], "modelrelay/developer")

                    # 2. mr_plan validate_only=True is read-only and reports undeclared_ignored_dirs
                    plan = make_plan("B1", head, [writer_task("T1")])
                    dry, is_err = mcp.call_tool("mr_plan", {"plan": plan, "validate_only": True})
                    self.assertFalse(is_err)
                    self.assertTrue(dry["validated"])
                    self.assertEqual(dry["warnings"], ["undeclared_ignored_dirs: ignored-dir"])
                    st2, _ = mcp.call_tool("mr_status", {})
                    self.assertEqual(st2["state"], "none")

                    # 3. mr_plan freeze
                    frozen, is_err = mcp.call_tool("mr_plan", {"plan": plan})
                    self.assertFalse(is_err)
                    self.assertEqual(frozen["state"], "eligible")

                    # 4. mr_activate_wave
                    wave, is_err = mcp.call_tool(
                        "mr_activate_wave",
                        {"batch": "B1", "skill_hash": TEST_SKILL_HASH, "relay_url": "http://127.0.0.1:1"},
                    )
                    self.assertFalse(is_err)
                    self.assertEqual(wave["waveSize"], 1)
                    a = wave["assignments"][0]
                    permit = a["permit"]
                    self.assertEqual(len(permit), 32)
                    self.assertNotIn(permit, a["dispatch"]["brief"])
                    self.assertIn("mr_submit", a["dispatch"]["brief"])

                    # 5. mr_submit (resume, progress, submit)
                    resumed, is_err = mcp.call_tool("mr_submit", {"action": "resume", "assignment": "B1.T1"})
                    self.assertFalse(is_err)
                    self.assertEqual(resumed["assignment"], "B1.T1")
                    self.assertNotIn(permit, json.dumps(resumed))

                    prog, is_err = mcp.call_tool(
                        "mr_submit", {"action": "progress", "assignment": "B1.T1", "milestone": "edited"}
                    )
                    self.assertFalse(is_err)
                    self.assertEqual(prog["lastMilestone"][0], "edited")

                    (repo / "src.txt").write_text("v1\n", encoding="utf-8")
                    sub, is_err = mcp.call_tool(
                        "mr_submit",
                        {
                            "assignment": "B1.T1",
                            "outcome": "updated src.txt",
                            "checks": {"unit": 0},
                            "deliverables": {"code": "src.txt"},
                        },
                    )
                    self.assertFalse(is_err)
                    self.assertEqual(sub["next"], "stop_and_return_done")

                    # Wrong permit must fail closed without leaking the supplied secret
                    bad_secret = "abcdef0123456789abcdef0123456789"
                    bad_settle, is_err = mcp.call_tool(
                        "mr_settle",
                        {
                            "assignment": "B1.T1",
                            "permit": bad_secret,
                            "native_id": "n1",
                            "child_id": "c1",
                            "skill_hash": a["skillHash"],
                        },
                    )
                    self.assertTrue(is_err)
                    self.assertEqual(bad_settle["code"], "dispatcher_required")
                    self.assertNotIn(bad_secret, json.dumps(bad_settle))
                    self.assertNotIn(permit, json.dumps(bad_settle))

                    # 6. mr_settle
                    settled, is_err = mcp.call_tool(
                        "mr_settle",
                        {
                            "assignment": "B1.T1",
                            "permit": permit,
                            "native_id": "n1",
                            "child_id": "c1",
                            "skill_hash": a["skillHash"],
                        },
                    )
                    self.assertFalse(is_err)
                    self.assertEqual(settled["state"], "verified")

                    # 7. mr_review with scoped diff
                    rev, is_err = mcp.call_tool(
                        "mr_review", {"batch": "B1", "diff_assignment": "B1.T1", "diff_filter": "all"}
                    )
                    self.assertFalse(is_err)
                    self.assertEqual(rev["settledSummary"]["settledCount"], 1)
                    self.assertEqual(rev["diff"]["changes"][0]["path"], "src.txt")
                    self.assertNotIn(permit, json.dumps(rev))
                    self.assertNotIn("permit_digest", json.dumps(rev))

                    # 8. mr_close requires explicit boolean attestations
                    missing_att, is_err = mcp.call_tool(
                        "mr_close",
                        {"action": "accept", "batch": "B1", "native_settled": True, "reason": "ok"},
                    )
                    self.assertTrue(is_err)
                    self.assertEqual(missing_att["code"], "review")

                    closed, is_err = mcp.call_tool(
                        "mr_close",
                        {
                            "action": "accept",
                            "batch": "B1",
                            "native_settled": True,
                            "scope_reviewed": True,
                            "checks_passed": True,
                            "reason": "independently verified",
                        },
                    )
                    self.assertFalse(is_err)
                    self.assertEqual(closed["state"], "accepted")
                    self.assertEqual(closed["activeAssignments"], [])
                finally:
                    stderr = mcp.close()
                    self.assertEqual(stderr, b"")

    def test_mcp_wave_capacity_mixed_and_writer_serialization(self):
        srv, url = start_capacity_server(max_parallel=2)
        self.addCleanup(srv.server_close)
        self.addCleanup(srv.shutdown)
        permit_dir = self.root / "external-permits"
        mcp = McpClient(CLI, self.env, self.repo, relay_url=url)
        try:
            mcp.request("initialize", {"roots": [{"uri": self.repo.as_uri()}]})
            # Writer + Reader + Writer: wave 1 must reserve 2 (writer+reader), wave 2 must serialize second writer!
            plan = make_plan(
                "W1",
                self.head,
                [
                    writer_task("T1", "src.txt", "modify"),
                    reader_task("T2"),
                    writer_task("T3", "second.txt", "create"),
                ],
            )
            _, is_err = mcp.call_tool("mr_plan", {"plan": plan})
            self.assertFalse(is_err)

            # Reject permit_dir inside repo
            bad_pd, is_err = mcp.call_tool(
                "mr_activate_wave",
                {"batch": "W1", "skill_hash": TEST_SKILL_HASH, "permit_dir": str(self.repo / "bad-permits")},
            )
            self.assertTrue(is_err)
            self.assertEqual(bad_pd["code"], "permit_path")

            wave, is_err = mcp.call_tool(
                "mr_activate_wave",
                {"batch": "W1", "skill_hash": TEST_SKILL_HASH, "permit_dir": str(permit_dir)},
            )
            self.assertFalse(is_err)
            self.assertEqual(wave["waveSize"], 2)
            self.assertEqual(wave["maxSlots"], 2)
            self.assertEqual(wave["maxConcurrentWriters"], 2)
            self.assertEqual(wave["capacityVerified"], True)
            self.assertNotIn("capacity", wave)
            a1, a2 = wave["assignments"]
            self.assertEqual(
                set(a1["dispatch"].keys()),
                {"role", "skill", "skillHash", "route", "isolation", "brief"},
            )
            self.assertNotIn("permit", a1)
            self.assertNotIn("permit", a2)
            self.assertTrue(Path(a1["permitFile"]).is_file())
            self.assertTrue(Path(a2["permitFile"]).is_file())
            self.assertFalse(a1["readOnly"])
            self.assertTrue(a2["readOnly"])

            # Reader finishes first, settles cleanly (auto-deleting permitFile)
            _, is_err = mcp.call_tool(
                "mr_submit",
                {
                    "assignment": "W1.T2",
                    "outcome": "inspected",
                    "checks": {"inspect": 0},
                    "deliverables": {"report": "ok"},
                },
            )
            self.assertFalse(is_err)
            s2, is_err = mcp.call_tool(
                "mr_settle",
                {
                    "assignment": "W1.T2",
                    "permit_file": a2["permitFile"],
                    "native_id": "n2",
                    "child_id": "c2",
                    "skill_hash": a2["skillHash"],
                },
            )
            self.assertFalse(is_err)
            self.assertTrue(s2["permitFileDeleted"])
            self.assertFalse(Path(a2["permitFile"]).exists())

            # Now writer edits and settles
            (self.repo / "src.txt").write_text("v1\n", encoding="utf-8")
            _, is_err = mcp.call_tool(
                "mr_submit",
                {
                    "assignment": "W1.T1",
                    "outcome": "edited",
                    "checks": {"unit": 0},
                    "deliverables": {"code": "src.txt"},
                },
            )
            self.assertFalse(is_err)
            s1, is_err = mcp.call_tool(
                "mr_settle",
                {
                    "assignment": "W1.T1",
                    "permit_file": a1["permitFile"],
                    "native_id": "n1",
                    "child_id": "c1",
                    "skill_hash": a1["skillHash"],
                },
            )
            self.assertFalse(is_err)
            self.assertTrue(s1["permitFileDeleted"])

            # Block and accept_settled on settled prefix [T1, T2] leaving T3 unsubmitted
            _, is_err = mcp.call_tool("mr_close", {"action": "block", "batch": "W1"})
            self.assertFalse(is_err)
            rev, _ = mcp.call_tool("mr_review", {"batch": "W1"})
            self.assertTrue(rev["settledSummary"]["canAcceptSettled"])
            part, is_err = mcp.call_tool(
                "mr_close",
                {
                    "action": "accept_settled",
                    "batch": "W1",
                    "native_settled": True,
                    "scope_reviewed": True,
                    "checks_passed": True,
                    "reason": "prefix verified",
                },
            )
            self.assertFalse(is_err)
            self.assertEqual(part["state"], "partially_accepted")
        finally:
            mcp.close()

    def test_mcp_role_scoping_and_multi_project_roots(self):
        repo_b = self.root / "repo_b"
        head_b = init_repo(repo_b)

        # Multi-root without explicit project MUST fail closed; explicit project isolates stores cleanly.
        multi = McpClient(CLI, self.env, self.root)
        try:
            multi.request(
                "initialize",
                {"roots": [{"uri": self.repo.as_uri()}, {"uri": repo_b.as_uri()}]},
            )
            ambig, is_err = multi.call_tool("mr_status", {})
            self.assertTrue(is_err)
            self.assertEqual(ambig["code"], "project_root")

            _, is_err = multi.call_tool(
                "mr_plan", {"project": str(self.repo), "plan": make_plan("BA", self.head, [writer_task("T1")])}
            )
            self.assertFalse(is_err)
            _, is_err = multi.call_tool(
                "mr_plan", {"project": str(repo_b), "plan": make_plan("BB", head_b, [writer_task("T1")])}
            )
            self.assertFalse(is_err)
            sa, _ = multi.call_tool("mr_status", {"project": str(self.repo)})
            sb, _ = multi.call_tool("mr_status", {"project": str(repo_b)})
            self.assertEqual(sa["batch"], "BA")
            self.assertEqual(sb["batch"], "BB")
        finally:
            multi.close()

        # Coordinator role scoping
        coord = McpClient(CLI, self.env, self.repo, role="coordinator")
        try:
            coord.request("initialize", {"roots": [{"uri": self.repo.as_uri()}]})
            tool_names = [t["name"] for t in coord.request("tools/list")["result"]["tools"]]
            self.assertEqual(tool_names, ["mr_status", "mr_activate_wave", "mr_settle", "mr_close"])
            denied_plan, is_err = coord.call_tool("mr_plan", {"plan": {}})
            self.assertTrue(is_err)
            self.assertEqual(denied_plan["code"], "role_denied")
            denied_accept, is_err = coord.call_tool(
                "mr_close",
                {
                    "action": "accept",
                    "batch": "BA",
                    "native_settled": True,
                    "scope_reviewed": True,
                    "checks_passed": True,
                    "reason": "no",
                },
            )
            self.assertTrue(is_err)
            self.assertEqual(denied_accept["code"], "role_denied")
            # Coordinator IS allowed to block
            blk, is_err = coord.call_tool("mr_close", {"action": "block", "batch": "BA"})
            self.assertFalse(is_err)
            self.assertEqual(blk["state"], "blocked")
        finally:
            coord.close()

        # Developer role scoping
        dev = McpClient(CLI, self.env, self.repo, role="developer")
        try:
            dev.request("initialize", {"roots": [{"uri": self.repo.as_uri()}]})
            tool_names = [t["name"] for t in dev.request("tools/list")["result"]["tools"]]
            self.assertEqual(tool_names, ["mr_status", "mr_submit"])
            denied, is_err = dev.call_tool("mr_close", {"action": "block", "batch": "BA"})
            self.assertTrue(is_err)
            self.assertEqual(denied["code"], "role_denied")
        finally:
            dev.close()

    def test_legacy_agent_cli_command_is_retired(self):
        p = subprocess.run([CLI, "agent", "status"], capture_output=True, text=True, timeout=10)
        self.assertNotEqual(p.returncode, 0)
        self.assertEqual(p.stdout, "")


class Pillar2LmStudioBackendPackaging(unittest.TestCase):
    def test_lmstudio_executables_and_manifests_retire_native_live(self):
        for exe in (LM_BACKEND, LM_OBSERVER, LM_FIXTURE):
            self.assertTrue(exe.is_file(), f"missing {exe}")
        lm_dir = Path("plugins/lmstudio-backend")
        self.assertFalse((lm_dir / "live.json").exists())
        self.assertFalse((lm_dir / "qualification.json").exists())

        def hello(exe: Path):
            req = json.dumps({"id": 1, "method": "hello", "params": {"min": 1, "max": 1}}).encode()
            proc = subprocess.run(
                [exe], input=len(req).to_bytes(4, "big") + req, capture_output=True, timeout=5
            )
            size = int.from_bytes(proc.stdout[:4], "big")
            return json.loads(proc.stdout[4 : 4 + size])["result"]

        self.assertEqual(
            hello(LM_BACKEND),
            {
                "plugin": "lmstudio",
                "version": 1,
                "capabilities": [
                    "validate",
                    "inspect",
                    "lifecycle",
                    "settings_schema",
                    "discover_models",
                    "starter_presets",
                    "http_cancel",
                    "raw_engine_benchmark",
                    "profile_calibration",
                ],
            },
        )
        self.assertEqual(
            hello(LM_OBSERVER),
            {
                "plugin": "lmstudio-observer",
                "version": 1,
                "capabilities": ["validate", "inspect", "observation"],
            },
        )
        self.assertNotIn("http_cancel", hello(LM_OBSERVER)["capabilities"])
        self.assertNotIn("raw_engine_benchmark", hello(LM_OBSERVER)["capabilities"])
        self.assertEqual(
            hello(LM_FIXTURE),
            {
                "plugin": "lmstudio-fixture",
                "version": 1,
                "capabilities": ["validate", "inspect", "simulation", "http_cancel"],
            },
        )

        # Manifests match hello replies exactly.
        for manifest_name, expected_id, expected_cap in (
            ("plugin.json", "lmstudio", "lifecycle"),
            ("observer.json", "lmstudio-observer", "observation"),
            ("fixture.json", "lmstudio-fixture", "simulation"),
        ):
            m = json.loads((lm_dir / manifest_name).read_bytes())
            self.assertEqual(m["id"], expected_id)
            self.assertIn(expected_cap, m["capabilities"])
            self.assertNotIn("qualification", m["capabilities"])


class Pillar3OpenCodeProviderPlugin(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(dir="local")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.cli = skills_cli.package(self.root / "portable")
        self.cfg = self.root / "isolated-config/opencode/opencode.json"
        plugins = self.cli.parent / "plugins"
        pins = json.loads((plugins / "pins.json").read_bytes())
        backend = skills_cli.stage_plugin(plugins, "lmstudio", Path("plugins/lmstudio-backend/plugin.json"), LM_BACKEND)
        pins["plugins"]["lmstudio"] = backend
        (plugins / "pins.json").write_text(json.dumps(pins), encoding="utf-8")
        self.relay = self.cli.parent / "config/relay.json"
        self.relay.parent.mkdir()
        self.preset = {
            "schema": 1,
            "backends": [{"id": "local", "plugin": "lmstudio", "endpoint": "127.0.0.1:1234",
                          "sha256": backend["executable_sha256"]}],
            "models": [{"id": "sample", "key": "private-model-key"}],
            "profiles": [
                {"id": "large", "model": "sample", "backend": "local", "context": 524288, "settings": {}},
                {"id": "small", "model": "sample", "backend": "local", "context": 131072, "settings": {}},
            ],
            "routes": [
                {"id": "architect", "profile": "large", "output_cap": 32768},
                {"id": "developer", "profile": "small", "input_limit": 114688, "output_cap": 16384},
            ],
            "roles": [{"id": "writer", "route": "developer"}],
        }
        self.pin_preset()

    def pin_preset(self):
        self.relay.write_text(json.dumps(self.preset), encoding="utf-8")
        self.relay.with_name("pins.json").write_text(
            json.dumps({"relay_sha256": skills_cli.sha256_file(self.relay)}), encoding="utf-8"
        )

    def test_provider_refreshes_aliases_and_limits_from_pinned_config(self):
        self.run_provider("install", answer="APPLY\n")
        original = self.cfg.read_bytes()
        self.preset["profiles"][1]["context"] = 65536
        self.preset["routes"] = [
            {"id": "developer", "profile": "small", "output_cap": 8192},
            {"id": "custom-route", "profile": "small", "input_limit": 50000, "output_cap": 2048},
        ]
        self.pin_preset()
        plan = self.run_provider("plan", "--target", "provider")
        self.assertIn("custom-route", plan)
        self.assertNotIn("private-model-key", plan)
        self.assertEqual(self.cfg.read_bytes(), original)
        self.run_provider("update", "--target", "provider", answer="APPLY\n")
        updated = json.loads(self.cfg.read_bytes())
        self.assertEqual(updated["mcp"], json.loads(original)["mcp"])
        models = updated["providers"]["modelrelay"]["models"]
        self.assertEqual(set(models), {"developer", "custom-route"})
        self.assertEqual(models["developer"]["limit"], {"context": 65536, "output": 8192})
        self.assertEqual(models["custom-route"]["limit"], {"context": 65536, "input": 50000, "output": 2048})
        self.assertNotIn("private-model-key", self.cfg.read_text(encoding="utf-8"))
        self.relay.unlink()
        self.run_provider("rollback", answer="APPLY\n")
        self.assertEqual(self.cfg.read_bytes(), original)
        self.run_provider("uninstall", answer="APPLY\n")

    def test_preset_changed_during_consent_is_rejected(self):
        with subprocess.Popen(
            [self.cli, "provider", "install", "opencode", "--config", self.cfg],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
        ) as proc:
            try:
                self.assertTrue(any("Type APPLY" in line for line in proc.stdout))
                self.preset["routes"][1]["input_limit"] = 90000
                self.pin_preset()
                _, err = proc.communicate("APPLY\n", timeout=15)
                self.assertNotEqual(proc.returncode, 0)
                self.assertIn("preset changed", err)
                self.assertFalse(self.cfg.exists())
            finally:
                if proc.poll() is None:
                    proc.kill()

    def test_invalid_preset_blocks_provider_but_not_mcp(self):
        self.relay.write_bytes(self.relay.read_bytes() + b" ")
        self.run_provider("install", answer="APPLY\n", ok=False)
        self.assertFalse(self.cfg.exists())
        for invalid in (0, 131073):
            self.preset["routes"][1]["input_limit"] = invalid
            self.pin_preset()
            self.run_provider("install", answer="APPLY\n", ok=False)
            self.assertFalse(self.cfg.exists())
        self.relay.unlink()
        self.run_provider("install", "--target", "mcp", answer="APPLY\n")
        self.assertEqual(set(json.loads(self.cfg.read_bytes())), {"mcp"})

    def run_provider(self, action: str, *extra, answer: str = "", ok: bool = True):
        args = [self.cli, "provider", action, "opencode", "--config", str(self.cfg), *extra]
        proc = subprocess.run(args, input=answer, capture_output=True, text=True, timeout=15)
        out = proc.stdout + proc.stderr
        if (proc.returncode == 0) != ok:
            raise AssertionError((action, proc.returncode, out[-400:]))
        return out

    def test_fresh_parent_dir_bom_apply_and_custom_relay_url_mcp_forwarding(self):
        # XDG_CONFIG_HOME exists, but its `opencode/` subdirectory does NOT exist yet!
        xdg = self.root / "fresh-xdg"
        xdg.mkdir()
        env = dict(os.environ, XDG_CONFIG_HOME=str(xdg))

        # PowerShell 5.1 prepends UTF-8 BOM (\ufeff) when piping strings to native executables.
        ins = subprocess.run(
            [self.cli, "provider", "install", "opencode", "--target", "all"],
            input="\ufeffAPPLY\r\n",
            env=env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            timeout=15,
        )
        self.assertEqual(ins.returncode, 0, ins.stdout + ins.stderr)

        # Immediately running status + update with a custom relay port must find the same receipt
        # and forward --relay-url to mcp.servers.modelrelay!
        st = subprocess.run(
            [self.cli, "provider", "status", "opencode", "--target", "all"],
            env=env,
            capture_output=True,
            text=True,
            timeout=15,
        )
        self.assertEqual(st.returncode, 0, st.stdout + st.stderr)
        self.assertIn("managed", st.stdout)

        upd = subprocess.run(
            [self.cli, "provider", "update", "opencode", "--target", "all", "--relay-url", "http://127.0.0.1:12999/v1"],
            input="\ufeffAPPLY\r\n",
            env=env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            timeout=15,
        )
        self.assertEqual(upd.returncode, 0, upd.stdout + upd.stderr)
        cfg = json.loads((xdg / "opencode/opencode.json").read_text(encoding="utf-8"))
        self.assertEqual(cfg["providers"]["modelrelay"]["settings"]["baseURL"], "http://127.0.0.1:12999/v1")
        cmd = cfg["mcp"]["servers"]["modelrelay"]["command"]
        self.assertEqual(cmd[-2:], ["--relay-url", "http://127.0.0.1:12999"])

    def test_transactional_install_update_drift_uninstall_rollback(self):
        # Seed existing unrelated settings, provider, and MCP server.
        self.cfg.parent.mkdir(parents=True)
        original = {
            "permission": {"*": "ask"},
            "providers": {"other": {"name": "Other", "settings": {"baseURL": "https://example.invalid"}}},
            "mcp": {"servers": {"keep_me": {"type": "local", "command": ["keep.exe"]}}},
        }
        original_text = json.dumps(original, indent=2) + "\n"
        self.cfg.write_text(original_text, encoding="utf-8")

        # Plan is read-only; declined APPLY leaves file byte-identical.
        plan_out = self.run_provider("plan")
        self.assertIn("providers.modelrelay, mcp.servers.modelrelay", plan_out)
        self.run_provider("install", answer="no\n", ok=False)
        self.assertEqual(self.cfg.read_text(encoding="utf-8"), original_text)

        # Non-loopback relay URL rejected before writing.
        self.run_provider("install", "--relay-url", "http://10.0.0.5:1236/v1", answer="APPLY\n", ok=False)
        self.assertEqual(self.cfg.read_text(encoding="utf-8"), original_text)

        # Install succeeds and merges surgically.
        self.run_provider("install", answer="APPLY\n")
        installed = json.loads(self.cfg.read_text(encoding="utf-8"))
        self.assertEqual(installed["permission"], {"*": "ask"})
        self.assertEqual(installed["providers"]["other"]["name"], "Other")
        self.assertEqual(installed["mcp"]["servers"]["keep_me"]["command"], ["keep.exe"])
        mr_prov = installed["providers"]["modelrelay"]
        self.assertEqual(mr_prov["models"]["architect"]["limit"], {"context": 524288, "output": 32768})
        self.assertEqual(
            mr_prov["models"]["developer"]["limit"],
            {"context": 131072, "input": 114688, "output": 16384},
        )
        self.assertNotIn("compaction", installed)
        self.assertEqual(mr_prov["body"], {"reasoning_effort": "high"})
        self.assertEqual(
            installed["mcp"]["servers"]["modelrelay"],
            {"type": "local", "command": [str(self.cli), "mcp"]},
        )

        # Update with custom loopback URL updates cleanly.
        self.run_provider("update", "--relay-url", "http://127.0.0.1:1299/v1", answer="APPLY\n")
        updated = json.loads(self.cfg.read_text(encoding="utf-8"))
        self.assertEqual(updated["providers"]["modelrelay"]["settings"]["baseURL"], "http://127.0.0.1:1299/v1")
        self.assertEqual(updated["providers"]["modelrelay"]["models"], mr_prov["models"])

        # External drift MUST block update/uninstall/rollback and preserve user edits.
        pre_drift_bytes = self.cfg.read_bytes()
        drifted_bytes = pre_drift_bytes + b" "
        self.cfg.write_bytes(drifted_bytes)
        for action in ("update", "uninstall", "rollback"):
            self.run_provider(action, answer="APPLY\n", ok=False)
            self.assertEqual(self.cfg.read_bytes(), drifted_bytes)

        # Restore exact pre-drift bytes -> uninstall removes ONLY ModelRelay keys and keeps everything else.
        self.cfg.write_bytes(pre_drift_bytes)
        self.run_provider("uninstall", answer="APPLY\n")
        uninstalled = json.loads(self.cfg.read_text(encoding="utf-8"))
        self.assertNotIn("modelrelay", uninstalled["providers"])
        self.assertNotIn("modelrelay", uninstalled["mcp"]["servers"])
        self.assertEqual(uninstalled["providers"]["other"]["name"], "Other")
        self.assertEqual(uninstalled["mcp"]["servers"]["keep_me"]["command"], ["keep.exe"])

        # Rollback restores updated state; second rollback refuses.
        self.run_provider("rollback", answer="APPLY\n")
        self.assertEqual(
            json.loads(self.cfg.read_text(encoding="utf-8"))["providers"]["modelrelay"]["settings"]["baseURL"],
            "http://127.0.0.1:1299/v1",
        )
        self.run_provider("rollback", answer="APPLY\n", ok=False)

    def test_no_silent_adoption_hardlink_pending_and_pin_safety(self):
        self.cfg.parent.mkdir(parents=True)
        # Pre-existing providers.modelrelay refuses silent adoption on install.
        self.cfg.write_text(json.dumps({"providers": {"modelrelay": {"name": "manual"}}}), encoding="utf-8")
        self.run_provider("install", answer="APPLY\n", ok=False)

        # Clean install into non-existent file, then rollback deletes the created file.
        self.cfg.unlink()
        self.run_provider("install", answer="APPLY\n")
        self.assertTrue(self.cfg.is_file())

        # Hardlink refusal
        link = self.root / "hardlink.json"
        os.link(self.cfg, link)
        self.run_provider("uninstall", answer="APPLY\n", ok=False)
        link.unlink()

        # Interrupted pending.json refusal
        receipt_path, = (self.cli.parent / "provider-state").glob("*/receipt.json")
        pending = receipt_path.with_name("pending.json")
        pending.write_text("{", encoding="utf-8")
        self.run_provider("rollback", answer="APPLY\n", ok=False)
        pending.unlink()

        # Valid rollback deletes newly created config file completely.
        self.run_provider("rollback", answer="APPLY\n")
        self.assertFalse(self.cfg.exists())

        # Tampered plugin hash in pins.json refuses execution.
        pins_path = self.cli.parent / "plugins/pins.json"
        pins = json.loads(pins_path.read_bytes())
        pins["plugins"]["opencode"]["executable_sha256"] = "0" * 64
        pins_path.write_text(json.dumps(pins), encoding="utf-8")
        self.run_provider("plan", ok=False)

    def test_isolated_opencode_binary_accepts_generated_provider_and_mcp_config(self):
        if not OPENCODE_EXE.is_file():
            self.skipTest("local OpenCode binary not installed")
        env = {
            k: os.environ[k]
            for k in ("SystemRoot", "WINDIR", "COMSPEC", "PATHEXT", "PATH")
            if k in os.environ
        }
        for key, name in {
            "HOME": "home",
            "USERPROFILE": "home",
            "OPENCODE_TEST_HOME": "home",
            "TEMP": "tmp",
            "TMP": "tmp",
            "APPDATA": "roam",
            "LOCALAPPDATA": "app",
            "XDG_CONFIG_HOME": "config",
            "XDG_CACHE_HOME": "cache",
            "XDG_STATE_HOME": "state",
            "XDG_DATA_HOME": "data",
        }.items():
            d = self.root / ("oc_" + name)
            d.mkdir(exist_ok=True)
            env[key] = str(d)
        closed = "http://127.0.0.1:1"
        env.update(
            OPENCODE_DISABLE_AUTOUPDATE="1",
            OPENCODE_DISABLE_MODELS_FETCH="1",
            OPENCODE_DISABLE_FREE_MODELS="1",
            OPENCODE_DISABLE_CLAUDE_CODE="1",
            OPENCODE_DISABLE_FILEWATCHER="1",
            DO_NOT_TRACK="1",
            NO_COLOR="1",
            NPM_CONFIG_OFFLINE="true",
            HTTP_PROXY=closed,
            HTTPS_PROXY=closed,
            NO_PROXY="localhost,127.0.0.1",
            OPENCODE_MODELS_URL=closed,
        )
        # Let `modelrelay provider install opencode` resolve XDG_CONFIG_HOME/opencode/opencode.json via plugin!
        proc = subprocess.run(
            [self.cli, "provider", "install", "opencode"],
            input="APPLY\n",
            env=env,
            cwd=self.root,
            capture_output=True,
            text=True,
            timeout=15,
        )
        self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)
        oc_cfg = self.root / "oc_config/opencode/opencode.json"
        self.assertTrue(oc_cfg.is_file())

        dbg = subprocess.run(
            [OPENCODE_EXE, "debug", "config", "--standalone"],
            env=env,
            cwd=self.root,
            capture_output=True,
            text=True,
            timeout=25,
        )
        self.assertEqual(dbg.returncode, 0, dbg.stderr)
        sources = json.loads(dbg.stdout)
        doc = next(s for s in sources if s.get("path") == str(oc_cfg))
        info = doc["info"]
        self.assertEqual(
            info["providers"]["modelrelay"]["models"]["architect"]["limit"],
            {"context": 524288, "output": 32768},
        )
        self.assertEqual(
            info["providers"]["modelrelay"]["models"]["developer"]["limit"],
            {"context": 131072, "input": 114688, "output": 16384},
        )
        self.assertEqual(
            info["mcp"]["servers"]["modelrelay"],
            {"type": "local", "command": [str(self.cli), "mcp"]},
        )


class Pillar4PluggableCustomProviderAndBinding(unittest.TestCase):
    def test_synthetic_custom_provider_and_binding_prove_zero_core_hardcoding(self):
        tmp = tempfile.TemporaryDirectory(dir="local")
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name).resolve()

        # Build a tiny standalone Rust synthetic provider + synthetic skill_binding executable offline
        # using rustc directly (std only, zero external crates!).
        provider_rs = root / "custom_provider.rs"
        provider_rs.write_text(
            r'''
use std::io::{self, Read, Write};
fn main() {
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    loop {
        let mut h = [0u8; 4];
        if stdin.read_exact(&mut h).is_err() { return; }
        let len = u32::from_be_bytes(h) as usize;
        let mut buf = vec![0u8; len];
        if stdin.read_exact(&mut buf).is_err() { return; }
        let s = String::from_utf8_lossy(&buf);
        let reply = if s.contains("\"hello\"") {
            r#"{"id":1,"result":{"plugin":"custom-agent","version":1,"capabilities":["skills_layout"]}}"#
        } else if s.contains("\"skills_layout\"") {
            r#"{"id":2,"result":{"skills_dir":".custom-agent/roles"}}"#
        } else {
            r#"{"id":2,"error":"rejected"}"#
        };
        let b = reply.as_bytes();
        stdout.write_all(&(b.len() as u32).to_be_bytes()).unwrap();
        stdout.write_all(b).unwrap();
        stdout.flush().unwrap();
    }
}
''',
            encoding="utf-8",
        )
        binding_rs = root / "custom_binding.rs"
        binding_rs.write_text(
            r'''
use std::io::{self, Read, Write};
fn main() {
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    loop {
        let mut h = [0u8; 4];
        if stdin.read_exact(&mut h).is_err() { return; }
        let len = u32::from_be_bytes(h) as usize;
        let mut buf = vec![0u8; len];
        if stdin.read_exact(&mut buf).is_err() { return; }
        let s = String::from_utf8_lossy(&buf);
        let reply = if s.contains("\"hello\"") {
            r###"{"id":1,"result":{"plugin":"custom-binding","version":1,"capabilities":["skill_binding"]}}"###
        } else if s.contains("\"binding\"") {
            r###"{"id":2,"result":{"id":"custom-binding","worker_md":"## Custom Platform\nVerify custom handshake.\n","dispatcher_md":"# Custom Dispatch\nCall custom_spawn_worker.\n"}}"###
        } else {
            r###"{"id":2,"error":"rejected"}"###
        };
        let b = reply.as_bytes();
        stdout.write_all(&(b.len() as u32).to_be_bytes()).unwrap();
        stdout.write_all(b).unwrap();
        stdout.flush().unwrap();
    }
}
''',
            encoding="utf-8",
        )
        portable = root / "portable"
        portable.mkdir()
        cli = portable / exe_name("modelrelay")
        shutil.copyfile(CLI, cli)
        p_dir = portable / "plugins/custom-agent"
        b_dir = portable / "plugins/custom-binding"
        p_dir.mkdir(parents=True)
        b_dir.mkdir(parents=True)
        p_exe = p_dir / exe_name("custom-provider")
        b_exe = b_dir / exe_name("custom-binding")
        subprocess.run(["rustc", str(provider_rs), "-o", str(p_exe)], check=True, capture_output=True)
        subprocess.run(["rustc", str(binding_rs), "-o", str(b_exe)], check=True, capture_output=True)

        p_manifest = p_dir / "plugin.json"
        p_manifest.write_text(
            json.dumps({
                "schema": 1, "host": 1, "kind": "provider", "id": "custom-agent", "version": "0.1.0",
                "executable": "custom-provider", "min": 1, "max": 1,
                "capabilities": ["skills_layout"],
            }),
            encoding="utf-8",
        )
        b_manifest = b_dir / "plugin.json"
        b_manifest.write_text(
            json.dumps({
                "schema": 1, "host": 1, "kind": "skill_binding", "id": "custom-binding", "version": "0.1.0",
                "executable": "custom-binding", "min": 1, "max": 1,
                "capabilities": ["skill_binding"],
            }),
            encoding="utf-8",
        )
        pins = {
            "schema": 1,
            "plugins": {
                "custom-agent": {
                    "kind": "provider",
                    "manifest_sha256": hashlib.sha256(p_manifest.read_bytes()).hexdigest(),
                    "executable_sha256": hashlib.sha256(p_exe.read_bytes()).hexdigest(),
                },
                "custom-binding": {
                    "kind": "skill_binding",
                    "manifest_sha256": hashlib.sha256(b_manifest.read_bytes()).hexdigest(),
                    "executable_sha256": hashlib.sha256(b_exe.read_bytes()).hexdigest(),
                },
            },
        }
        (portable / "plugins/pins.json").write_text(json.dumps(pins), encoding="utf-8")

        # `modelrelay discover` lists both inertly without executing them!
        disc = subprocess.run([cli, "discover", portable], capture_output=True, text=True, check=True)
        self.assertEqual(json.loads(disc.stdout), ["custom-agent", "custom-binding"])

        repo = root / "project"
        head = init_repo(repo)
        res = subprocess.run(
            [cli, "skills", "install", repo, "--provider", "custom-agent", "--binding", "custom-binding"],
            input="APPLY\n",
            capture_output=True,
            text=True,
            timeout=15,
        )
        self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
        self.assertFalse((repo / ".opencode").exists())
        dev_skill = repo / ".custom-agent/roles/modelrelay-developer/SKILL.md"
        arch_skill = repo / ".custom-agent/roles/modelrelay-architect/SKILL.md"
        self.assertTrue(dev_skill.is_file())
        self.assertIn("Binding: custom-binding", dev_skill.read_text(encoding="utf-8"))
        self.assertIn("custom_spawn_worker", arch_skill.read_text(encoding="utf-8"))
        self.assertNotIn("delegate_task", arch_skill.read_text(encoding="utf-8"))
        self.assertNotIn(".opencode", arch_skill.read_text(encoding="utf-8"))

        # Commit custom skills and prove `modelrelay mcp` auto-pins the custom Developer SHA-256 via receipt!
        dev_sha = hashlib.sha256(dev_skill.read_bytes()).hexdigest()
        subprocess.run(["git", "-c", "core.autocrlf=false", "add", ".custom-agent"], cwd=repo, check=True)
        subprocess.run(
            ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", "commit", "-qm", "custom skills"],
            cwd=repo,
            check=True,
        )
        new_head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=repo, text=True).strip()
        env = dict(os.environ, MODELRELAY_AGENT_HOME=str(root / "agent-home"))
        mcp = McpClient(cli, env, repo)
        try:
            mcp.request("initialize", {"roots": [{"uri": repo.as_uri()}]})
            _, is_err = mcp.call_tool("mr_plan", {"plan": make_plan("C1", new_head, [writer_task("T1")])})
            self.assertFalse(is_err)
            wave, is_err = mcp.call_tool(
                "mr_activate_wave", {"batch": "C1", "relay_url": "http://127.0.0.1:1"}
            )
            self.assertFalse(is_err)
            self.assertEqual(wave["assignments"][0]["skillHash"], dev_sha)
        finally:
            mcp.close()

    def test_unified_plugins_layout_coexists_with_backend_provider_and_binding(self):
        """All plugin kinds (backend + provider + skill_binding) live under one plugins/ with one pins.json."""
        tmp = tempfile.TemporaryDirectory(dir="local")
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name).resolve()
        portable = root / "operator"
        portable.mkdir()
        cli = portable / "modelrelay.exe"
        shutil.copy2(CLI, cli)

        plugins_dir = portable / "plugins"
        # Stage opencode provider + t3-code platform + lmstudio backend together under plugins/
        pins = {"schema": 1, "plugins": {}}
        for kind, pid, manifest_src, exe_src in (
            (
                "backend",
                "lmstudio",
                Path("plugins/lmstudio-backend/plugin.json").resolve(),
                LM_BACKEND,
            ),
            (
                "provider",
                "opencode",
                Path("plugins/opencode-provider/plugin.json").resolve(),
                Path("local/opencode-provider-build/debug/opencode-provider.exe").resolve(),
            ),
            (
                "platform",
                "t3-code",
                Path("plugins/t3-code/plugin.json").resolve(),
                Path("local/t3-code-build/debug/t3-code.exe").resolve(),
            ),
        ):
            dst = plugins_dir / pid
            dst.mkdir(parents=True, exist_ok=True)
            m_dst = dst / "plugin.json"
            e_dst = dst / exe_src.name
            shutil.copy2(manifest_src, m_dst)
            shutil.copy2(exe_src, e_dst)
            pins["plugins"][pid] = {
                "kind": kind,
                "manifest_sha256": hashlib.sha256(m_dst.read_bytes()).hexdigest(),
                "executable_sha256": hashlib.sha256(e_dst.read_bytes()).hexdigest(),
            }
        pins_path = plugins_dir / "pins.json"
        pins_path.write_text(json.dumps(pins, indent=2), encoding="utf-8")

        config = portable / "config"
        config.mkdir()
        relay = {
            "schema": 1,
            "backends": [
                {
                    "id": "local",
                    "plugin": "lmstudio",
                    "sha256": pins["plugins"]["lmstudio"]["executable_sha256"],
                    "endpoint": "127.0.0.1:1234",
                }
            ],
            "models": [{"id": "m1", "key": "test-model"}],
            "profiles": [
                {
                    "id": "architect",
                    "model": "m1",
                    "backend": "local",
                    "context": 8192,
                    "settings": {"load": {"fields": []}, "prediction": {"fields": []}},
                },
                {
                    "id": "developer",
                    "model": "m1",
                    "backend": "local",
                    "context": 8192,
                    "settings": {"load": {"fields": []}, "prediction": {"fields": []}},
                },
            ],
            "routes": [
                {"id": "architect", "profile": "architect", "output_cap": 1024},
                {"id": "developer", "profile": "developer", "output_cap": 1024},
            ],
            "roles": [
                {"id": "architect", "route": "architect"},
                {"id": "developer", "route": "developer"},
            ],
        }
        relay_path = config / "relay.json"
        relay_path.write_text(json.dumps(relay, indent=2), encoding="utf-8")
        config_pins = {"relay_sha256": hashlib.sha256(relay_path.read_bytes()).hexdigest()}
        (config / "pins.json").write_text(json.dumps(config_pins, indent=2), encoding="utf-8")

        # 1. `modelrelay discover` lists all 3 plugins inertly from the single plugins/ directory.
        disc = subprocess.run([cli, "discover", portable], capture_output=True, text=True, check=True)
        self.assertEqual(json.loads(disc.stdout), ["lmstudio", "opencode", "t3-code"])

        # 2. `modelrelay doctor --port 0` verifies the unified config/ + plugins/ layout offline.
        self.assertFalse((config / "plugins").exists())
        self.assertFalse((portable / "live").exists())
        doc = subprocess.run([cli, "doctor", "--port", "0"], capture_output=True, text=True)
        self.assertEqual(doc.returncode, 0, doc.stdout + doc.stderr)
        self.assertIn(f"ModelRelay {WS_VER}", doc.stdout)
        self.assertIn("Plugin lmstudio v0.1.0 SHA-256", doc.stdout)
        self.assertIn(pins["plugins"]["lmstudio"]["manifest_sha256"], doc.stdout)

        # 3. Tampering with plugins/pins.json or removing lmstudio fails closed.
        orig_pins = pins_path.read_bytes()
        tampered = json.loads(orig_pins)
        del tampered["plugins"]["lmstudio"]
        pins_path.write_text(json.dumps(tampered, indent=2), encoding="utf-8")
        bad = subprocess.run([cli, "doctor", "--port", "0"], capture_output=True, text=True)
        self.assertNotEqual(bad.returncode, 0)

        tampered2 = json.loads(orig_pins)
        tampered2["plugins"]["lmstudio"]["executable_sha256"] = "0" * 64
        pins_path.write_text(json.dumps(tampered2, indent=2), encoding="utf-8")
        bad2 = subprocess.run([cli, "doctor", "--port", "0"], capture_output=True, text=True)
        self.assertNotEqual(bad2.returncode, 0)

        # Restoring original pins.json makes doctor pass again.
        pins_path.write_bytes(orig_pins)
        ok_again = subprocess.run([cli, "doctor", "--port", "0"], capture_output=True, text=True)
        self.assertEqual(ok_again.returncode, 0, ok_again.stdout + ok_again.stderr)


if __name__ == "__main__":
    unittest.main()

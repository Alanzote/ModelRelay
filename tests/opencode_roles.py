"""Opt-in OpenCode skill delivery through the compiled proxy and isolated native peer."""
import base64
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import unittest

import opencode_compat
import skills_cli
from fixtures.opencode_peer import _completion, _matching_result
from supervised import setup, running
from supervised_peer import parallel_profile

ROLES = {"architect": "architect", "coordinator": "developer",
         "developer": "developer"}


def use_public_routes(argv):
    path = argv[2] / "relay.json"
    cfg = json.loads(path.read_bytes())
    cfg["profiles"][1] = parallel_profile()
    for role, route in zip(cfg["roles"], cfg["routes"]):
        role["route"] = route["id"] = ROLES[route["profile"]]
        route["output_cap"] = 32768
    path.write_bytes(json.dumps(cfg).encode())
    argv[3] = hashlib.sha256(path.read_bytes()).hexdigest()
    argv[5] = "90"


class RoleDelivery(opencode_compat.OpenCodeFixture):
    def test_image_attachment_and_native_read(self):
        # One synthetic PNG. Inspect only the backend request in memory.
        png = ("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk"
               "+A8AAQUBAScY42YAAAAASUVORK5CYII=")
        path = self.repo / "pixel.png"
        path.write_bytes(base64.b64decode(png, validate=True))
        models = self.provider["models"]
        for model in models.values():
            self.assertEqual(model["capabilities"],
                             dict(input=["text", "image"], output=["text"], tools=True))

        with setup(12) as (backend, argv):
            backend.parallel = True
            use_public_routes(argv)
            with running(argv) as client:
                for route, enabled in (("architect", True), ("developer", True),
                                       ("architect", False)):
                    if not enabled:
                        models[route]["capabilities"]["input"] = ["text"]
                    self.configure("http://" + client.address + "/v1")
                    for read in (False, True):
                        observed = []

                        def respond(request, context):
                            self.assertEqual(context, opencode_compat.ROUTES[route])
                            images = [part["image_url"]["url"]
                                      for message in request["messages"]
                                      if isinstance(message.get("content"), list)
                                      for part in message["content"]
                                      if part.get("type") == "image_url"]
                            observed.append((len(images), images == ["data:image/png;base64," + png]))
                            kind = "tool_call" if read and len(observed) == 1 else "answer"
                            return _completion(request["model"], True, kind, str(path), None)

                        backend.chat_reply = respond
                        args = [] if read else ["--file", str(path)]
                        output = self.cli("run", "--model", "modelrelay/" + route,
                                          "--title", "PNG fixture", "--format", "json",
                                          *args, "Inspect the fixture.")
                        events = [json.loads(line) for line in output.splitlines() if line]
                        calls = [e["part"] for e in events if e["type"] == "tool_use"]
                        self.assertEqual([(c["tool"], c["state"]["status"]) for c in calls],
                                         [("read", "completed")] if read else [])
                        expected = [(0, False)] if read else []
                        expected.append((1, True) if enabled else (0, False))
                        self.assertEqual(observed, expected, (route, read, enabled))
                client.until(active=0, queued=0, completed=9, failed=0, transitions=2,
                             reloads=0, pre_admission_rejections={})

    def test_oversize_error_visible_in_opencode(self):
        # JSON escaping grows this synthetic stdin past the wire limit without
        # triggering the client's character-count heuristic first. Deliberately
        # withhold a valid summary so fallback cannot mask the original error.
        with setup(8) as (backend, argv):
            backend.parallel = True
            use_public_routes(argv)
            with running(argv) as client:
                self.configure("http://" + client.address + "/v1")
                backend.chat_reply = lambda request, context: _completion(
                    request["model"], True, "answer", None, None)
                result = subprocess.run(
                    [opencode_compat.EXE, "run", "--model", "modelrelay/architect",
                     "--title", "Oversize fixture", "--format", "json", "--standalone"],
                    input=b"\x01" * 1500000, capture_output=True, timeout=35,
                    env=self.env, cwd=self.repo)
                self.assertNotEqual(result.returncode, 0)
                events = [json.loads(line) for line in result.stdout.splitlines() if line]
                self.assertTrue(any(e["type"] == "error" and
                                    "8388608 bytes. Compact" in e["error"]["message"]
                                    for e in events))
                self.assertEqual(client.get()["pre_admission_rejections"],
                                 {"request_too_large": 1})

    def test_long_session_and_native_compaction(self):
        # Real standalone client, synthetic backend usage and summary. No real
        # session data, shared server, live LM Studio or provider settings.
        headings = ["## Objective", "## Requirements", "## Decisions", "## Work State",
                    "### Completed", "### Active", "### Blocked", "## Next Move",
                    "## Relevant Files", "## Important Context"]
        summary = "\n\n".join(h + "\n- Fixture." for h in headings)
        sizes, summaries = [], []

        def respond(request, context):
            messages = request["messages"]
            sizes.append(len(json.dumps(messages, separators=(",", ":")).encode()))
            compact = "<template>" in str(messages[-1]["content"])
            summaries.append(compact)
            frames = _completion(request["model"], True, "answer", None, None)
            if compact:
                return frames.replace(b"MODELRELAY_OK", json.dumps(summary)[1:-1].encode())
            if len(sizes) == 2:
                # Trigger the pinned client's native compactor without an engine.
                return frames.replace(b'"prompt_tokens": 10', b'"prompt_tokens": 521000').replace(
                    b'"total_tokens": 15', b'"total_tokens": 521005')
            return frames

        with setup(10) as (backend, argv):
            backend.parallel = True
            use_public_routes(argv)
            backend.chat_reply = respond
            with running(argv) as client:
                self.configure("http://" + client.address + "/v1")
                session = None
                for length in (530000, 550000, 80):
                    args = ["--session", session] if session else ["--title", "Long fixture"]
                    result = subprocess.run(
                        [opencode_compat.EXE, "run", "--model", "modelrelay/architect",
                         *args, "--format", "json", "--standalone"],
                        input=b"test " * (length // 5), capture_output=True, timeout=35,
                        env=self.env, cwd=self.repo)
                    self.assertEqual(result.returncode, 0, "standalone continuation failed")
                    events = [json.loads(line) for line in result.stdout.splitlines() if line]
                    self.assertTrue(any(e["type"] == "text" and
                                        e["part"]["text"].strip() == "MODELRELAY_OK"
                                        for e in events))
                    ids = {e["sessionID"] for e in events if e.get("sessionID")}
                    self.assertTrue(len(ids) == 1 and (session is None or ids == {session}))
                    session = ids.pop()
                self.assertGreater(sizes[1], 1024 * 1024)
                self.assertTrue(any(summaries[2:-1]))
                self.assertFalse(summaries[-1])
                self.assertLess(sizes[-1], 65536)
                client.until(active=0, queued=0, completed=len(sizes), failed=0,
                             transitions=0, reloads=0, pre_admission_rejections={})

    def test_missing_or_wrong_tool_receipt(self):
        expected = "First section\n\nLast section"
        valid = dict(role="tool", tool_call_id="call_modelrelay_read", content=expected)
        self.assertTrue(_matching_result([valid], expected))
        for invalid in (dict(valid, content="First section"),
                        dict(valid, tool_call_id="unrelated"),
                        dict(valid, role="user"),
                        dict(valid, content="Other role")):
            self.assertFalse(_matching_result([invalid], expected))
        self.assertFalse(_matching_result([valid, dict(role="user")], expected))

    def test_skill_bodies_through_proxy(self):
        self.deliver(ROLES, ("architect", "coordinator", "developer", "architect"), 2)

    def test_research_skill_delivery_stays_on_architect(self):
        mapping = json.loads(Path("roles/v2.7/routes.json").read_bytes())["research"]
        self.assertEqual(mapping, dict.fromkeys(("architect", "coordinator"), "modelrelay/architect"))
        self.deliver({role: route.split("/")[1] for role, route in mapping.items()},
                     ("architect", "coordinator", "architect", "architect"), 0)

    def test_alpha_skill_delivery(self):
        self.deliver(ROLES, ("architect", "coordinator", "developer", "architect"), 2, alpha=True)

    def deliver(self, routes, sequence, transitions, alpha=False):
        directory = self.repo / ".opencode" / "skills"
        cli, bundle = skills_cli.package(self.repo.parent / "operator")
        skills_cli.command(cli, "install", self.repo, "APPLY\n")
        if alpha:
            bundle = cli.parent / "skills-v3-alpha6"
            subprocess.run([sys.executable, "-B", "tools/render_roles_v3_alpha6.py", bundle], check=True)
            subprocess.run([cli, "skills", "update", "--alpha", self.repo], input="APPLY\n",
                           capture_output=True, text=True, check=True)
        for path in skills_cli.FILES:
            self.assertEqual((directory / path).read_bytes(), (bundle / path).read_bytes())
        with setup(8) as (backend, argv):
            backend.parallel = True
            use_public_routes(argv)
            with running(argv) as client:
                self.configure("http://" + client.address + "/v1")
                catalog = {name for name in self.cli("models").splitlines()
                           if name.startswith("modelrelay/")}
                self.assertEqual(catalog, {"modelrelay/architect", "modelrelay/developer"})
                for i, role in enumerate(sequence):
                    name = "modelrelay-" + role
                    route = routes[role]
                    document = (directory / name / "SKILL.md").read_text(encoding="utf8")
                    header, body = document.split("\n---\n", 1)
                    self.assertIn("name: " + name, header)
                    self.assertTrue(body.strip())
                    replies = []

                    def respond(request, context):
                        self.assertEqual(context, opencode_compat.ROUTES[route])
                        self.assertIs(request.get("stream"), True)
                        self.assertTrue(request.get("reasoning_effort") == "high")
                        self.assertEqual(request.get("max_tokens",
                                                     request.get("max_completion_tokens")), 32768)
                        self.assertTrue(any(t.get("function", {}).get("name") == "skill"
                                            for t in request.get("tools", [])))
                        if not replies:
                            kind = "tool_call"
                        else:
                            self.assertEqual(len(replies), 1)
                            matched = _matching_result(request["messages"], body.strip())
                            kind = "answer" if matched else "failed"
                        replies.append(kind)
                        return _completion(request["model"], True, kind, None, name)

                    backend.chat_reply = respond
                    output = self.cli("run", "--model", "modelrelay/" + route, "--title",
                                      "Role delivery", "--format", "json",
                                      "Load the " + name + " skill.")
                    self.assertEqual(replies, ["tool_call", "answer"], role)
                    events = [json.loads(x) for x in output.splitlines() if x.strip()]
                    tools = [e["part"] for e in events if e["type"] == "tool_use"]
                    self.assertEqual(len(tools), 1)
                    self.assertTrue(tools[0]["tool"] == "skill"
                                    and tools[0]["state"]["status"] == "completed")
                    self.assertTrue(any(e["type"] == "text" and
                                        e["part"]["text"].strip() == "MODELRELAY_OK"
                                        for e in events))
                    client.until(active=0, queued=0, completed=2*(i+1), failed=0)
                client.until(startup=1, transitions=transitions, reused=7-transitions, reloads=0,
                             attempts=8, admitted=8, completed=8, blocked=True)
                self.assertEqual(backend.sessions, 1)
                self.assertEqual(backend.calls.count("loadModel"), 1 + transitions)
                self.assertEqual(backend.calls.count("unloadModel"), transitions)
        skills_cli.command(cli, "uninstall", self.repo, "APPLY\n")
        for path in skills_cli.FILES:
            self.assertFalse((directory / path).exists())


if __name__ == "__main__":
    unittest.main()

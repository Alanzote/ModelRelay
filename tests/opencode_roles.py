"""Opt-in OpenCode skill delivery through the compiled proxy and isolated native peer."""
import hashlib
import json
import unittest

import opencode_compat
import skills_cli
from fixtures.opencode_peer import _completion, _matching_result
from supervised import setup, running

ROLES = {"architect": "architect", "coordinator": "developer",
         "developer": "developer"}


def use_public_routes(argv):
    path = argv[2] / "relay.json"
    cfg = json.loads(path.read_bytes())
    for role, route in zip(cfg["roles"], cfg["routes"]):
        role["route"] = route["id"] = ROLES[route["profile"]]
        route["output_cap"] = 32768
    path.write_bytes(json.dumps(cfg).encode())
    argv[3] = hashlib.sha256(path.read_bytes()).hexdigest()
    argv[5] = "90"


class RoleDelivery(opencode_compat.OpenCodeFixture):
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
        directory = self.repo / ".opencode" / "skills"
        cli, bundle = skills_cli.package(self.repo.parent / "operator")
        skills_cli.command(cli, "install", self.repo, "APPLY\n")
        for path in skills_cli.FILES:
            self.assertEqual((directory / path).read_bytes(), (bundle / path).read_bytes())
        with setup(8) as (backend, argv):
            use_public_routes(argv)
            with running(argv) as client:
                self.configure("http://" + client.address + "/v1")
                catalog = {name for name in self.cli("models").splitlines()
                           if name.startswith("modelrelay/")}
                self.assertEqual(catalog, {"modelrelay/architect", "modelrelay/developer"})
                for i, role in enumerate(("architect", "coordinator", "developer", "architect")):
                    name = "modelrelay-" + role
                    route = ROLES[role]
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
                client.until(startup=1, transitions=2, reused=5, reloads=0,
                             attempts=8, admitted=8, completed=8, blocked=True)
                self.assertEqual(backend.sessions, 1)
                self.assertEqual(backend.calls.count("loadModel"), 3)
                self.assertEqual(backend.calls.count("unloadModel"), 2)
        skills_cli.command(cli, "uninstall", self.repo, "APPLY\n")
        for path in skills_cli.FILES:
            self.assertFalse((directory / path).exists())


if __name__ == "__main__":
    unittest.main()

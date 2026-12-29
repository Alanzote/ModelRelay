"""Opt-in OpenCode 2.7.0 acceptance using only disposable local fixtures."""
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
from _platform import IS_WINDOWS, plugin_bin
from fixtures.opencode_peer import peer

EXE = (
    Path(os.environ.get("APPDATA", "")) / "npm/node_modules/@opencode/cli/bin/opencode.exe"
    if IS_WINDOWS
    else Path(shutil.which("opencode") or "")
)
PROVIDER_EXE = plugin_bin("local/opencode-provider-build", "opencode-provider")
ROUTES = {"architect": 524288, "developer": 131072}
OUTPUT_CAPS = {"architect": 32768, "developer": 16384}
NATIVE = "@opencode/ai/providers/openai-compatible"


def load_provider_fragment():
    def frame(seq, method, params):
        body = json.dumps(dict(id=seq, method=method, params=params)).encode()
        return len(body).to_bytes(4, "big") + body

    routes = [dict(id=name, context=context, output_cap=OUTPUT_CAPS[name]) for name, context in ROUTES.items()]
    payload = frame(1, "hello", {"min": 1, "max": 1}) + frame(2, "provider_fragment", {"routes": routes})
    proc = subprocess.run([PROVIDER_EXE], input=payload, capture_output=True, timeout=10, check=True)
    data = proc.stdout
    replies = []
    while data:
        size = int.from_bytes(data[:4], "big")
        replies.append(json.loads(data[4:4 + size]))
        data = data[4 + size:]
    return replies[1]["result"]


def environment(root):
    env = {k: os.environ[k] for k in ("SystemRoot", "WINDIR", "COMSPEC", "PATHEXT", "PATH")
           if k in os.environ}
    for key, name in {
        "HOME": "home", "USERPROFILE": "home", "OPENCODE_TEST_HOME": "home",
        "TEMP": "tmp", "TMP": "tmp", "APPDATA": "roam", "LOCALAPPDATA": "app",
        "XDG_CONFIG_HOME": "config", "XDG_CACHE_HOME": "cache",
        "XDG_STATE_HOME": "state", "XDG_DATA_HOME": "data",
    }.items():
        directory = root / name
        directory.mkdir(exist_ok=True)
        env[key] = str(directory)
    closed = "http://127.0.0.1:1"
    env.update(OPENCODE_DISABLE_AUTOUPDATE="1", OPENCODE_DISABLE_MODELS_FETCH="1",
               OPENCODE_DISABLE_FREE_MODELS="1", OPENCODE_DISABLE_CLAUDE_CODE="1",
               OPENCODE_DISABLE_FILEWATCHER="1", DO_NOT_TRACK="1", NO_COLOR="1",
               NPM_CONFIG_OFFLINE="true", HTTP_PROXY=closed, HTTPS_PROXY=closed,
               NO_PROXY="localhost,127.0.0.1", OPENCODE_MODELS_URL=closed)
    return env


class OpenCodeFixture(unittest.TestCase):
    def setUp(self):
        if IS_WINDOWS:
            self.assertEqual(hashlib.sha256(EXE.read_bytes()).hexdigest(),
                             "c5b30f63511b44e04f3d1c4a5474ee03133e2549047032f932d9e7cb4f121522")
        tmp = tempfile.TemporaryDirectory(dir="local")
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name).resolve()
        self.env = environment(root)
        self.repo = root / "repo"
        self.repo.mkdir()
        subprocess.run(["git", "init", "--quiet"], cwd=self.repo, env=self.env,
                       capture_output=True, timeout=10, check=True)
        self.config = root / "config/opencode/opencode.json"
        self.config.parent.mkdir()
        self.provider = load_provider_fragment()["providers"]["modelrelay"]
        self.assertEqual(self.provider["package"], NATIVE)
        self.assertEqual(set(self.provider["models"]), set(ROUTES))
        for name, context in ROUTES.items():
            self.assertEqual(self.provider["models"][name]["name"], "ModelRelay " + name.title())
            self.assertEqual(self.provider["models"][name]["limit"],
                             dict(context=context, output=OUTPUT_CAPS[name]))

    def cli(self, *args):
        result = subprocess.run([EXE, *args, "--standalone"], env=self.env, cwd=self.repo,
                                stdin=subprocess.DEVNULL, timeout=25, capture_output=True)
        # Never echo diagnostic output, tool data, prompts or session identifiers.
        self.assertEqual(result.returncode, 0, "standalone CLI failed")
        return result.stdout.decode("utf-8")

    def configure(self, url, package=NATIVE):
        self.assertTrue(url.startswith("http://127.0.0.1:"))
        self.provider.update(package=package, settings={"baseURL": url})
        self.config.write_text(json.dumps({"providers": {"modelrelay": self.provider}}),
                               encoding="utf-8")

    def run_tool(self, responder, route, tool):
        output = self.cli("run", "--model", "modelrelay/" + route, "--title", "Fixture",
                          "--format", "json", "Use the disposable " + tool + " fixture.")
        records = [json.loads(line) for line in output.splitlines() if line.strip()]
        calls = [r["part"] for r in records if r["type"] == "tool_use"]
        self.assertEqual(len(calls), 1)
        self.assertTrue(calls[0]["tool"] == tool and calls[0]["state"]["status"] == "completed")
        self.assertTrue(calls[0]["id"] == "call_modelrelay_read")
        self.assertTrue(any(r["type"] == "text" and
                            r["part"]["text"].strip() == "MODELRELAY_OK" for r in records))
        self.assertEqual(len(responder.events), 2)
        first, second = responder.events
        self.assertEqual([first["response_kind"], second["response_kind"]], ["tool_call", "answer"])
        self.assertTrue(second["matching_tool_result"])
        for event in responder.events:
            self.assertEqual(event["route"], route)
            self.assertTrue(event["stream"] and event["high_effort"] and event["offered_" + tool])
            self.assertEqual(event["output_cap"], OUTPUT_CAPS[route])


class OpenCode(OpenCodeFixture):
    def test_restricted_session_rejects_unadvertised_read(self):
        path = self.repo / "fixture.txt"
        path.write_text("RELAY_FIXTURE_73", encoding="ascii")
        with peer(tool=True, file_path=path, request_hidden_read=True) as responder:
            self.configure(responder.base_url)
            cfg = json.loads(self.config.read_bytes())
            cfg["permission"] = {"*": "deny", "bash": {"python -B fixture.py": "allow"}}
            self.config.write_text(json.dumps(cfg), encoding="utf-8")
            build = next(a for a in json.loads(self.cli("debug", "agents")) if a["id"] == "build")
            rules = build["permissions"]
            deny = dict(action="*", resource="*", effect="deny")
            allow = dict(action="shell", resource="python -B fixture.py", effect="allow")
            self.assertTrue(deny in rules and allow in rules and rules.index(deny) < rules.index(allow))
            output = self.cli("run", "--model", "modelrelay/developer", "--title", "Fixture",
                              "--format", "json", "Use the disposable read fixture.")
            records = [json.loads(line) for line in output.splitlines() if line.strip()]
            calls = [r["part"] for r in records if r["type"] == "tool_use"]
            self.assertEqual(len(calls), 1)
            self.assertTrue(calls[0]["tool"] == "read" and calls[0]["id"] == "call_modelrelay_read")
            self.assertEqual(calls[0]["state"]["status"], "error")
            self.assertFalse("RELAY_FIXTURE_73" in output)
            self.assertEqual([e["response_kind"] for e in responder.events], ["tool_call", "failed"])
            self.assertFalse(any(e["offered_read"] or e["matching_tool_result"]
                                 for e in responder.events))

    def test_catalog_and_native_read(self):
        path = self.repo / "fixture.txt"
        path.write_text("RELAY_FIXTURE_73", encoding="ascii")
        with peer(tool=True, file_path=path) as responder:
            self.configure(responder.base_url)
            sources = json.loads(self.cli("debug", "config"))
            matches = [s for s in sources if "modelrelay" in
                       s.get("info", {}).get("providers", {})]
            self.assertTrue(len(matches) == 1 and Path(matches[0]["path"]) == self.config)
            models = {v for v in self.cli("models").splitlines() if v.startswith("modelrelay/")}
            self.assertEqual(models, {"modelrelay/" + k for k in ROUTES})
            self.run_tool(responder, "developer", "read")

    def test_project_override_and_skill(self):
        directory = self.repo / ".opencode/skills/modelrelay-test"
        directory.mkdir(parents=True)
        (directory / "SKILL.md").write_text(
            "---\nname: modelrelay-test\ndescription: Local fixture.\n---\nRELAY_FIXTURE_73\n",
            encoding="utf-8")
        with peer() as lower, peer(skill="modelrelay-test") as upper:
            self.configure(lower.base_url)
            project = load_provider_fragment()
            historical = json.loads(Path("reference/opencode/provider-fragment.json").read_bytes())
            alias = historical["providers"]["modelrelay"]["package"]
            self.assertEqual(alias, "aisdk:@ai-sdk/openai-compatible")
            project["providers"]["modelrelay"]["package"] = alias
            project["providers"]["modelrelay"]["settings"]["baseURL"] = upper.base_url
            (self.repo / "opencode.json").write_text(json.dumps(project), encoding="utf-8")
            self.run_tool(upper, "architect", "skill")
            self.assertEqual(lower.events, [])


if __name__ == "__main__":
    unittest.main()

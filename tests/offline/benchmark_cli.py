"""End-to-end offline acceptance tests for `modelrelay benchmark` CLI against pinned `bench-backend.exe`.

Zero live GPU/LM Studio/OpenCode mutations: runs exclusively in disposable temp folders under `local/`.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from _platform import REPO_ROOT as ROOT, cli_bin, exe_name, plugin_bin, stage_manifest

CLI = cli_bin()
BENCH_BACKEND_EXE = plugin_bin("local/mock-build", "bench-backend")
BENCH_BACKEND_MANIFEST = ROOT / "tests" / "fixtures" / "mock-backend" / "bench-plugin.json"
TASKBOARD_SUITE = ROOT / "benchmarks" / "taskboard"
RUST_WIRELOG_SUITE = ROOT / "benchmarks" / "rust-wirelog"
RE_BINARY_SUITE = ROOT / "benchmarks" / "re-binary"
RE_BINARY_MCP_MANIFEST = ROOT / "benchmarks" / "re-binary" / "benchmark-suite-mcp.json"


def sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def free_port() -> int:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def stage_install(root: Path) -> tuple[Path, int]:
    """Create a minimal verified operator install dir with pinned `bench-backend.exe`."""
    install_dir = root / "install"
    plugins_dir = install_dir / "plugins"
    plugin_dir = plugins_dir / "mock-bench"
    config_dir = install_dir / "config"
    plugin_dir.mkdir(parents=True)
    config_dir.mkdir(parents=True)

    exe_dst = plugin_dir / exe_name("bench-backend")
    manifest_dst = plugin_dir / "plugin.json"
    shutil.copy2(BENCH_BACKEND_EXE, exe_dst)
    stage_manifest(BENCH_BACKEND_MANIFEST, manifest_dst)

    exe_hash = sha256_file(exe_dst)
    manifest_hash = sha256_file(manifest_dst)
    pins_plugins = {
        "schema": 1,
        "plugins": {
            "mock-bench": {
                "kind": "backend",
                "manifest_sha256": manifest_hash,
                "executable_sha256": exe_hash,
            }
        },
    }
    (plugins_dir / "pins.json").write_text(json.dumps(pins_plugins, indent=2), encoding="utf8")

    port = free_port()
    relay_doc = {
        "schema": 1,
        "backends": [
            {
                "id": "mock-bench",
                "plugin": "mock-bench",
                "sha256": exe_hash,
                "endpoint": f"127.0.0.1:{port}",
            }
        ],
        "models": [{"id": "primary", "key": "mock/model-7b"}],
        "profiles": [
            {
                "id": "alpha",
                "model": "primary",
                "backend": "mock-bench",
                "context": 32768,
                "max_parallel": 1,
                "unified_kv_cache": False,
                "switch_grace_ms": 0,
                "settings": {"lanes": 2, "mtp": False},
            },
            {
                "id": "beta",
                "model": "primary",
                "backend": "mock-bench",
                "context": 65536,
                "max_parallel": 2,
                "unified_kv_cache": True,
                "switch_grace_ms": 0,
                "settings": {
                    "lanes": 4,
                    "mtp": False,
                    "maxParallelPredictions": 2,
                    "useUnifiedKvCache": True,
                },
            },
        ],
        "routes": [
            {"id": "alpha", "profile": "alpha", "output_cap": 4096},
            {"id": "beta", "profile": "beta", "input_limit": 57344, "output_cap": 8192},
        ],
        "roles": [
            {"id": "architect", "route": "alpha"},
            {"id": "developer", "route": "beta"},
        ],
    }
    relay_bytes = (json.dumps(relay_doc, indent=2) + "\n").encode("utf8")
    (config_dir / "relay.json").write_bytes(relay_bytes)
    relay_hash = hashlib.sha256(relay_bytes).hexdigest()
    pins_cfg = {"relay_sha256": relay_hash}
    (config_dir / "pins.json").write_bytes((json.dumps(pins_cfg, indent=2) + "\n").encode("utf8"))
    return install_dir, port


def run_cli(*args: str, stdin_text: str | None = None, check: bool = True) -> subprocess.CompletedProcess:
    proc = subprocess.run(
        [str(CLI), "benchmark", *args],
        input=stdin_text,
        capture_output=True,
        text=True,
        timeout=120,
    )
    if check and proc.returncode != 0:
        raise AssertionError(
            f"CLI benchmark {' '.join(args)} failed (code {proc.returncode}):\n"
            f"STDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}"
        )
    return proc


class BenchmarkCliAcceptance(unittest.TestCase):
    def setUp(self):
        self.assertTrue(CLI.is_file(), f"Missing {CLI}")
        self.assertTrue(BENCH_BACKEND_EXE.is_file(), f"Missing {BENCH_BACKEND_EXE}")
        (ROOT / "local").mkdir(exist_ok=True)
        self.tmp = tempfile.TemporaryDirectory(dir=ROOT / "local", prefix="bench-accept-")
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.install_dir, _ = stage_install(self.root)

    def test_calibrate_preview_run_apply_and_foreign_resident(self):
        root = self.install_dir
        relay, pins = (root / "config" / name for name in ("relay.json", "pins.json"))

        def snapshot():
            return {p: sha256_file(p) if p.is_file() else None for p in root.rglob("*")}

        args = ["calibrate", "--install-dir", str(root), "--model", "model-3b",
                "--profile-id", "gamma", "--model-id", "small", "--backend", "mock-bench",
                "--context", "8192", "--slots", "2", "--unified-kv", "--json",
                "--set", "lanes=6", "--set", "mtp=true", "--set", "test.ratio=0.5",
                "--set", 'test.obj={"a":1,"b":2}', "--set", "test.mode=auto"]
        before = snapshot()
        preview = json.loads(run_cli(*args).stdout)
        self.assertTrue(preview["preflight"]["ok"])
        self.assertEqual((preview["model_action"], preview["profile_action"]), ("add", "add"))
        self.assertEqual(preview["proposed"]["settings"], {
            "lanes": 6, "mtp": True, "test.ratio": 0.5, "test.obj": {"a": 1, "b": 2},
            "test.mode": "auto"})
        self.assertEqual(before, snapshot())

        measured = json.loads(run_cli(*args, "--run").stdout)
        self.assertEqual(measured["resolved_model_key"], "mock/model-3b")
        self.assertEqual(measured["canonical_settings"]["maxParallelPredictions"], 2)
        artifact = json.loads(Path(measured["artifact"]).read_bytes())
        self.assertEqual(artifact["load_ms"], 42)
        self.assertNotIn("canonical_settings", artifact)
        refused = run_cli(*args, "--run", "--apply", stdin_text="NO\n", check=False)
        self.assertNotEqual(refused.returncode, 0)
        self.assertEqual([before[p] for p in (relay, pins)], [sha256_file(p) for p in (relay, pins)])

        for context in (8192, 16384):
            args[args.index("--context") + 1] = str(context)
            proc = run_cli(*args, "--run", "--apply", stdin_text="APPLY\n")
            self.assertIn("+++ b/config/relay.json", proc.stderr)
            result = json.loads(proc.stdout)
            self.assertTrue(Path(result["applied"]["backup_dir"]).is_dir())
            self.assertEqual(json.loads(pins.read_bytes())["relay_sha256"], sha256_file(relay))
            doc = json.loads(relay.read_bytes())
            self.assertEqual(len(doc["models"]), 2)
            self.assertEqual(doc["models"][-1], {"id": "small", "key": "mock/model-3b"})
            self.assertEqual(len(doc["profiles"]), 3)
            self.assertEqual(doc["profiles"][-1]["context"], context)
            self.assertEqual(doc["profiles"][-1]["settings"], measured["canonical_settings"])

        plugin = root / "plugins" / "mock-bench"
        (plugin / "fault.txt").write_text("foreign", encoding="utf8")
        before = snapshot()
        failure = run_cli(*args, "--run", "--apply", stdin_text="APPLY\n", check=False)
        self.assertNotEqual(failure.returncode, 0)
        self.assertIn("foreign", failure.stderr)
        self.assertEqual(before, snapshot())

        manifest = plugin / "plugin.json"
        data = json.loads(manifest.read_bytes())
        data["capabilities"].remove("profile_calibration")
        manifest.write_text(json.dumps(data), encoding="utf8")
        plugin_pins = plugin.parent / "pins.json"
        data = json.loads(plugin_pins.read_bytes())
        data["plugins"]["mock-bench"]["manifest_sha256"] = sha256_file(manifest)
        plugin_pins.write_text(json.dumps(data), encoding="utf8")
        self.assertIn("profile_calibration", run_cli(*args, check=False).stderr)

    def test_native_calibration_against_isolated_peer(self):
        sys.path.insert(0, str(ROOT / "tests" / "fixtures"))
        from supervised_peer import backend, profile

        def frame(i, method, params):
            data = json.dumps(dict(id=i, method=method, params=params)).encode()
            return len(data).to_bytes(4, "big") + data

        plugin = plugin_bin("local/lmstudio-plugin", "lmstudio-backend")
        settings = profile("developer")["settings"]
        for fault in ("", "drift", "foreign"):
            with self.subTest(fault=fault), backend() as peer:
                peer.fault = fault
                if fault == "foreign":
                    peer.info = dict(type="llm", modelKey="other", identifier="other",
                                     instanceReference="unowned", deviceIdentifier=None)
                params = dict(endpoint="127.0.0.1:%d" % peer.server_address[1],
                              model="model", context=65536, unified_kv_cache=True,
                              settings={f["key"]: f["value"] for f in settings["load"]["fields"]})
                request = frame(1, "hello", {"min": 1, "max": 1}) + frame(2, "calibrate_profile", params)
                proc = subprocess.run([plugin], input=request, capture_output=True, timeout=15)
                offset = 4 + int.from_bytes(proc.stdout[:4], "big")
                reply = json.loads(proc.stdout[offset + 4:])
                if fault:
                    self.assertIn("error", reply)
                else:
                    actual = reply["result"]["canonical_settings"]
                    for group in ("load", "prediction"):
                        self.assertCountEqual(actual[group]["fields"], settings[group]["fields"])
                self.assertEqual(peer.calls.count("loadModel"), int(fault != "foreign"))
                self.assertEqual(peer.calls.count("unloadModel"), int(fault != "foreign"))
                self.assertEqual(peer.info is None, fault != "foreign")

    def test_discover_verify_prefill_sweep_switch_compare_promote(self):
        inst = str(self.install_dir)

        # 1. Discover host, backend, and raw-engine runtimes
        disc = json.loads(run_cli("discover", "--install-dir", inst, "--json").stdout)
        self.assertEqual(len(disc["backends"]), 1)
        b = disc["backends"][0]
        self.assertEqual(b["id"], "mock-bench")
        self.assertTrue(b["supports_raw_engine"])
        rt_ids = [r["id"] for r in b["raw_engine"]["runtimes"]]
        self.assertEqual(rt_ids, ["mock-rt-fast", "mock-rt-slow"])
        self.assertEqual(disc["configured_profiles"], ["alpha", "beta"])

        # 2. Verify preview writes zero artifacts
        preview = json.loads(
            run_cli("verify", "--profile", "alpha", "--suite", "single", "--install-dir", inst, "--json").stdout
        )
        self.assertTrue(preview["preview"])
        self.assertEqual(len(preview["plan"]["candidates"]), 1)
        self.assertFalse((self.install_dir / "benchmarks").exists())

        # 3. Verify live execution over backend-lifecycle mode
        verify_out = json.loads(
            run_cli(
                "verify",
                "--profile",
                "alpha",
                "--suite",
                "single",
                "--output-tokens",
                "32",
                "--install-dir",
                inst,
                "--run",
                "--json",
            ).stdout
        )
        run_dir = Path(verify_out["run_dir"])
        self.assertTrue((run_dir / "plan.json").is_file())
        self.assertTrue((run_dir / "trials.jsonl").is_file())
        self.assertTrue((run_dir / "summary.json").is_file())
        self.assertTrue((run_dir / "summary.csv").is_file())
        self.assertTrue(verify_out["summary"]["completed"])
        self.assertEqual(verify_out["summary"]["candidates"][0]["status"], "pass")

        # 4. Prefill across two raw runtimes (exact_token_eval)
        prefill_spec = {
            "schema": 1,
            "mode": "prefill",
            "engine": "raw_engine",
            "backend_id": "mock-bench",
            "profiles": ["alpha"],
            "runtimes": ["mock-rt-fast", "mock-rt-slow"],
            "suite": "prefill_sizes",
            "prefill_sizes": [1024, 2048],
            "rounds": 1,
            "output_tokens": 16,
            "skip_preflight_process_check": True,
        }
        prefill_spec_path = self.root / "prefill-spec.json"
        prefill_spec_path.write_text(json.dumps(prefill_spec), encoding="utf8")
        prefill_out = json.loads(
            run_cli(
                "sweep",
                "--spec",
                str(prefill_spec_path),
                "--install-dir",
                inst,
                "--run",
                "--json",
            ).stdout
        )
        cands = prefill_out["summary"]["candidates"]
        self.assertEqual(len(cands), 2)
        self.assertGreater(
            cands[0]["median_prefill_tps"],
            cands[1]["median_prefill_tps"],
        )

        # 5. Raw-engine parameter sweep (two single-candidate runs to test A/B compare & regression gate)
        fast_spec = {
            "schema": 1,
            "mode": "sweep",
            "engine": "raw_engine",
            "backend_id": "mock-bench",
            "profiles": ["beta"],
            "runtimes": ["mock-rt-fast"],
            "contexts": [65536],
            "slots": [2],
            "axes": [{"key": "mtp", "values": [True]}],
            "suite": "single",
            "rounds": 1,
            "output_tokens": 32,
            "skip_preflight_process_check": True,
        }
        slow_spec = dict(fast_spec, runtimes=["mock-rt-slow"], axes=[{"key": "mtp", "values": [False]}])
        fast_p = self.root / "fast.json"
        slow_p = self.root / "slow.json"
        fast_p.write_text(json.dumps(fast_spec), encoding="utf8")
        slow_p.write_text(json.dumps(slow_spec), encoding="utf8")

        fast_run = json.loads(
            run_cli("sweep", "--spec", str(fast_p), "--install-dir", inst, "--run", "--json").stdout
        )
        slow_run = json.loads(
            run_cli("sweep", "--spec", str(slow_p), "--install-dir", inst, "--run", "--json").stdout
        )
        fast_id = fast_run["summary"]["run_id"]
        slow_id = slow_run["summary"]["run_id"]

        # Named baseline + compare + fail-on-regression gate
        run_cli("baseline", "set", "fast-base", fast_id, "--install-dir", inst, "--json")
        baselines = json.loads(run_cli("baseline", "list", "--install-dir", inst, "--json").stdout)
        self.assertEqual(baselines["baselines"]["fast-base"], fast_id)

        cmp_fail = run_cli(
            "compare",
            "fast-base",
            slow_id,
            "--fail-on-regression",
            "5",
            "--install-dir",
            inst,
            "--json",
            check=False,
        )
        self.assertNotEqual(cmp_fail.returncode, 0)
        cmp_json = json.loads(cmp_fail.stdout)
        self.assertFalse(cmp_json["passed"])
        self.assertTrue(cmp_json["regressions"])

        # 6. Switch suite between configured profiles
        switch_out = json.loads(
            run_cli(
                "switch",
                "--profiles",
                "alpha,beta",
                "--rounds",
                "1",
                "--install-dir",
                inst,
                "--run",
                "--json",
            ).stdout
        )
        self.assertEqual(len(switch_out["summary"]["candidates"]), 2)
        self.assertTrue(all(c["median_switch_ms"] is not None for c in switch_out["summary"]["candidates"]))

        # 7. Promote winning candidate (`mtp: true`) into `config/relay.json` transactionally
        promote_out = json.loads(
            run_cli(
                "promote",
                fast_id,
                "--profile",
                "beta",
                "--install-dir",
                inst,
                "--json",
                stdin_text="APPLY\n",
            ).stdout
        )
        self.assertTrue(promote_out["applied"])
        self.assertTrue(Path(promote_out["backup_dir"]).is_dir())
        updated_relay = json.loads((self.install_dir / "config" / "relay.json").read_text(encoding="utf8"))
        beta_prof = next(p for p in updated_relay["profiles"] if p["id"] == "beta")
        self.assertEqual(beta_prof["settings"]["mtp"], True)

    def test_backend_lifecycle_refuses_foreign_resident_fail_closed(self):
        plugin_dir = self.install_dir / "plugins" / "mock-bench"
        (plugin_dir / "fault.txt").write_text("foreign\n", encoding="utf8")
        proc = run_cli(
            "verify",
            "--profile",
            "alpha",
            "--suite",
            "single",
            "--install-dir",
            str(self.install_dir),
            "--run",
            check=False,
        )
        self.assertNotEqual(proc.returncode, 0)
        self.assertIn("refusing to evict", proc.stderr.lower())

    @unittest.skipUnless(os.name == "nt", "verified preset control uses Windows named pipes")
    def test_matrix_restores_preset_and_exports_diagnostics(self):
        from unittest.mock import patch
        from _platform import diagnostics_env
        import presets_cli

        fixture = presets_cli.Presets()
        with presets_cli.setup() as (peer, argv):
            fixture.stage(argv)
            suite = self.root / "sample"
            (suite / "template").mkdir(parents=True)
            (suite / "prompt.md").write_text("sample", encoding="utf8")
            manifest = dict(schema=1, id="sample", name="Sample", template_dir="template",
                            prompt_file="prompt.md", assertions=dict(require_batch_accepted=False,
                                                                   min_commits_added=0))
            (suite / "benchmark-suite.json").write_text(json.dumps(manifest), encoding="utf8")
            agent = self.root / "agent.cmd"
            agent.write_text("@exit /b 0\n", encoding="ascii")
            cmd = [fixture.cli, "benchmark", "matrix", "--presets", "base,compact",
                   "--suites", suite, "--driver", "cli", "--opencode-bin", agent, "--run", "--json"]
            with patch.dict(os.environ, diagnostics_env(self.root / "data with spaces")), presets_cli.running(argv):
                original = fixture.files()
                report = subprocess.run(cmd, capture_output=True, text=True, timeout=60)
                self.assertEqual(report.returncode, 0, report.stderr)
                results = json.loads(report.stdout)
                self.assertEqual(results["passed"], 2, results)
                for cell in results["cells"]:
                    self.assertTrue((Path(cell["run_dir"]) / "diagnostics.export.jsonl").is_file())
                self.assertEqual(fixture.command("list")["active_preset"], "base")
                cmd[4] = "compact"
                report = subprocess.run(cmd + ["--merge-mcp", self.root / "missing.json"],
                                        capture_output=True, text=True, timeout=45)
                self.assertNotEqual(report.returncode, 0)
                self.assertIn("missing MCP file", report.stderr)
                self.assertEqual(fixture.command("list")["active_preset"], "base")
                self.assertEqual(original, fixture.files())
                self.assertNotIn("loadModel", peer.calls)

    def test_agentic_cli_driver_runs_in_disposable_workspace_and_cleans_up(self):
        from skills_cli import stage_plugin, OPENCODE_MANIFEST, OPENCODE_EXE
        from unittest.mock import patch
        global_cfg = self.root / "config-home/opencode/opencode.json"
        global_cfg.parent.mkdir(parents=True)
        global_cfg.write_bytes(b'{"unrelated": true}')
        isolated = patch.dict(os.environ, XDG_CONFIG_HOME=str(global_cfg.parent.parent))
        isolated.start()
        self.addCleanup(isolated.stop)
        plugins = self.install_dir / "plugins"
        pins = plugins / "pins.json"
        data = json.loads(pins.read_bytes())
        data["plugins"]["opencode"] = stage_plugin(plugins, "opencode", OPENCODE_MANIFEST, OPENCODE_EXE)
        pins.write_text(json.dumps(data), encoding="utf8")
        # Create a disposable suite with a synthetic CLI stub that makes a clean commit.
        suite_dir = self.root / "mini-suite"
        tmpl_dir = suite_dir / "template"
        tmpl_dir.mkdir(parents=True)
        (tmpl_dir / "hello.txt").write_text("baseline\n", encoding="utf8")
        (suite_dir / "prompt.md").write_text("Work in {{dest}} v{{version}}", encoding="utf8")
        # Hidden oracle check stored outside template/ using {{suite_dir}} and {{dest}}
        oracle_dir = suite_dir / "oracle"
        oracle_dir.mkdir(parents=True)
        (oracle_dir / "check.py").write_text(
            "import pathlib, sys\n"
            "ws = pathlib.Path(sys.argv[1])\n"
            "assert (ws / 'result.txt').read_text(encoding='utf-8').strip() == 'done'\n",
            encoding="utf8",
        )
        manifest = {
            "schema": 1,
            "id": "mini-agentic",
            "name": "Mini Agentic Suite",
            "template_dir": "template",
            "prompt_file": "prompt.md",
            "install_local_opencode_mcp": False,
            "checks": [
                {"name": "py-check", "program": "python", "args": ["-c", "import pathlib; assert pathlib.Path('result.txt').is_file()"]},
                {"name": "hidden-oracle", "program": "python", "args": ["-B", "{{suite_dir}}/oracle/check.py", "{{dest}}"]},
            ],
            "assertions": {
                "require_clean_git": True,
                "require_batch_accepted": False,
                "require_zero_permits": True,
                "require_zero_worktrees": True,
                "min_commits_added": 1,
            },
        }
        (suite_dir / "benchmark-suite.json").write_text(json.dumps(manifest, indent=2), encoding="utf8")

        stub_cmd = self.root / "fake-agent.cmd"
        stub_cmd.write_text(
            "@echo off\r\n"
            "echo done> result.txt\r\n"
            "git add result.txt\r\n"
            "git commit -m \"stub work\" >nul 2>&1\r\n"
            "exit /b 0\r\n",
            encoding="ascii",
        )

        out = json.loads(
            run_cli(
                "agentic",
                "--suite",
                str(suite_dir),
                "--driver",
                "cli",
                "--opencode-bin",
                str(stub_cmd),
                "--skip-relay-check",
                "--install-dir",
                str(self.install_dir),
                "--run",
                "--json",
            ).stdout
        )
        run_dir = Path(out["run_dir"])
        ag = out["summary"]["agentic"]
        self.assertTrue(ag["passed"], ag)
        self.assertEqual(ag["commits_added"], 1)
        self.assertTrue(ag["git_clean"])
        # Disposable workspace cleaned up automatically by default
        self.assertFalse((run_dir / "workspace").exists())
        config = self.install_dir / "config"
        cfg = json.loads((config / "relay.json").read_bytes())
        cfg["presets"] = [{"id": arm, "routes": [
            {"id": "alpha", "profile": "alpha", "input_limit": 1024, "output_cap": cap}]}
            for arm, cap in [("small", 512), ("large", 2048)]]
        relay = config / "relay.json"
        relay.write_text(json.dumps(cfg), encoding="utf8")
        (config / "pins.json").write_text(json.dumps({"relay_sha256": sha256_file(relay)}), encoding="utf8")
        merge = self.root / "extra.json"
        servers = {"example": {"type": "local", "command": ["sample"]}}
        merge.write_text(json.dumps({"mcp": {"servers": servers}}), encoding="utf8")
        before = merge.read_bytes()
        manifest["install_local_opencode_mcp"] = True
        (suite_dir / "benchmark-suite.json").write_text(json.dumps(manifest), encoding="utf8")
        common = ["--install-dir", str(self.install_dir), "--json"]
        opts = ["--merge-mcp", str(merge), "--skip-relay-check", *common]
        for passed in (True, False):
            stage = json.loads(run_cli("stage", "--suite", str(suite_dir), "--preset", "small", *opts).stdout)
            ws = Path(stage["workspace_dir"])
            doc = json.loads((ws / "opencode.json").read_bytes())
            limits = doc["providers"]["modelrelay"]["models"]["alpha"]["limit"]
            self.assertEqual(limits, {"context": cfg["profiles"][0]["context"], "input": 1024, "output": 512})
            self.assertEqual(doc["mcp"]["servers"]["example"], servers["example"])
            self.assertIn("modelrelay", doc["mcp"]["servers"])
            if passed:
                subprocess.run([str(stub_cmd)], cwd=ws, check=True)
            final = json.loads(run_cli("finalize", stage["run_id"], *common).stdout)
            self.assertEqual(final["summary"]["agentic"]["passed"], passed)
            self.assertEqual(ws.exists(), not passed)
            self.assertTrue((Path(stage["run_dir"]) / "check-hidden-oracle.log").exists())
        second = self.root / "second-suite"
        shutil.copytree(suite_dir, second)
        manifest["id"] = "second"
        (second / "benchmark-suite.json").write_text(json.dumps(manifest), encoding="utf8")
        matrix = ["matrix", "--presets", "small,large", "--suites", f"{suite_dir},{second}",
                  "--driver", "cli", "--opencode-bin", str(stub_cmd), *opts]
        existing = set((self.install_dir / "benchmarks").iterdir())
        self.assertEqual(len(json.loads(run_cli(*matrix).stdout)["cells"]), 4)
        self.assertEqual(set((self.install_dir / "benchmarks").iterdir()), existing)
        result = json.loads(run_cli(*matrix, "--run").stdout)
        self.assertEqual(result["passed"], 4, result)
        directory = Path(result["run_dir"])
        self.assertEqual(json.loads((directory / "matrix-summary.json").read_bytes()), result)
        self.assertEqual((directory / "matrix-summary.csv").read_text().count("PASS"), 4)
        self.assertEqual(merge.read_bytes(), before)
        self.assertEqual(global_cfg.read_bytes(), b'{"unrelated": true}')
        # Verify all bundled repo suite manifests load cleanly in preview mode too
        for suite_path, expected_id in (
            (TASKBOARD_SUITE, "taskboard"),
            (RUST_WIRELOG_SUITE, "rust-wirelog"),
            (RE_BINARY_SUITE, "re-binary"),
            (RE_BINARY_MCP_MANIFEST, "re-binary-mcp"),
        ):
            preview = json.loads(
                run_cli(
                    "agentic",
                    "--suite",
                    str(suite_path),
                    "--install-dir",
                    str(self.install_dir),
                    "--json",
                ).stdout
            )
            self.assertTrue(preview["preview"])
            self.assertEqual(preview["suite"]["id"], expected_id)


if __name__ == "__main__":
    unittest.main()

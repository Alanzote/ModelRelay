"""Independent wire peer for the actual host and separately built plugin."""
import base64
import hashlib
import json
import shutil
import socket
import subprocess
import sys
import tempfile
import unittest
from contextlib import contextmanager
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from _platform import cli_bin, plugin_bin, stage_manifest

FIXTURES = Path("plugins/lmstudio-backend/fixtures")
PLUGIN = plugin_bin("local/lmstudio-plugin", "lmstudio-observer")
CLI = cli_bin()
RESIDENT = json.loads((FIXTURES / "residents.json").read_bytes())["result"][0]
PREDICTION = {"fields": [{"key": f"prediction.{i}", "value": i} for i in range(9)]}
THREADS = {"key": "llm.load.llama.cpuThreadPoolSize", "value": 8}


def profile(name):
    load = json.loads((FIXTURES / f"{name}-sdk-native.json").read_bytes())
    load["fields"].append(THREADS.copy())
    return dict(id=name, backend="local", model="sample",
                context=524288 if name == "architect" else 65536,
                settings=dict(load=load, prediction=PREDICTION))


@contextmanager
def isolated():
    with tempfile.TemporaryDirectory(dir="local") as temp, socket.socket() as listener:
        root = Path(temp)
        directory = root / "plugins" / "lmstudio-observer"
        directory.mkdir(parents=True)
        stage_manifest(Path("plugins/lmstudio-backend/observer.json"), directory / "plugin.json")
        image = Path(shutil.copy(PLUGIN, directory))
        listener.bind(("127.0.0.1", 0))
        listener.listen(1)
        listener.settimeout(3)
        address = "127.0.0.1:%d" % listener.getsockname()[1]
        config = dict(schema=1, backends=[dict(id="local", plugin="lmstudio-observer",
                                               sha256=hashlib.sha256(image.read_bytes()).hexdigest(),
                                               endpoint=address)],
                      models=[dict(id="sample", key=RESIDENT["modelKey"])],
                      profiles=[profile("architect"), profile("developer")],
                      roles=[dict(id="writer", route="fast")],
                      routes=[dict(id="fast", profile="developer", output_cap=128)])
        yield root, config, listener


def read_frame(reader):
    # Only short, masked client text frames are expected from this adapter.
    kind, size = reader.read(2)
    if kind != 129 or not size & 128 or size == 255:
        raise AssertionError("unexpected client frame")
    length = int.from_bytes(reader.read(2), "big") if size == 254 else size & 127
    mask = reader.read(4)
    payload = reader.read(length)
    return json.loads(bytes(b ^ mask[i % 4] for i, b in enumerate(payload)))


def send_frame(conn, data):
    body = data if isinstance(data, bytes) else json.dumps(data).encode()
    size = len(body)
    prefix = bytes([size]) if size < 126 else b"\x7e" + size.to_bytes(2, "big")
    conn.sendall(b"\x81" + prefix + body)


def handshake(conn, reader, mode):
    if reader.readline(4096) != b"GET /llm HTTP/1.1\r\n":
        raise AssertionError("wrong namespace")
    finish_handshake(conn, reader, mode)


def finish_handshake(conn, reader, mode):
    headers = {}
    while True:
        line = reader.readline(4096)
        if line == b"\r\n":
            break
        key, val = line.split(b":", 1)
        headers[key.lower()] = val.strip()
    if mode == "redirect":
        address = "127.0.0.1:%d" % conn.getsockname()[1]
        conn.sendall(f"HTTP/1.1 302 Found\r\nLocation: ws://{address}/other\r\n\r\n".encode())
        return
    key = headers[b"sec-websocket-key"] + b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
    accept = base64.b64encode(hashlib.sha1(key).digest())
    conn.sendall(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n"
                 b"Connection: Upgrade\r\nSec-WebSocket-Accept: " + accept + b"\r\n\r\n")
    auth = read_frame(reader)
    if (set(auth) != {"authVersion", "clientIdentifier", "clientPasskey"}
            or auth["authVersion"] != 1 or not auth["clientIdentifier"].startswith("guest:")
            or len(auth["clientPasskey"]) != 48):
        raise AssertionError("invalid guest handshake")
    send_frame(conn, {"success": mode != "denied"})


def peer(conn, reader, mode):
    handshake(conn, reader, mode)
    if mode in ("redirect", "denied"):
        return
    empty = mode in ("empty", "appeared")
    sequence = ["listLoaded", "listLoaded"] if empty else [
        "listLoaded", "getLoadConfig", "getBasePredictionConfig", "listLoaded"]
    for call_id, method in enumerate(sequence):
        expected = dict(type="rpcCall", callId=call_id, endpoint=method)
        if method != "listLoaded":
            expected["parameter"] = {"specifier": {"type": "instanceReference",
                                                     "instanceReference": RESIDENT["instanceReference"]}}
        if read_frame(reader) != expected:
            raise AssertionError(f"expected only {method} at {call_id}")
        if mode == "oversized":
            conn.sendall(b"\x81\x7f" + (1048577).to_bytes(8, "big"))
            return
        if mode == "remote":
            send_frame(conn, dict(type="rpcError", callId=call_id, error="private-remote-error"))
            return
        if mode == "timeout":
            return  # Keep socket open while awaiting the client's deadline.
        if method == "listLoaded":
            result = [] if empty else [RESIDENT.copy()]
            if mode == "multiple":
                result.append(dict(RESIDENT, instanceReference="second"))
            if call_id and mode == "appeared":
                result.append(RESIDENT)
            if call_id and mode in ("identifier", "instanceReference", "modelKey"):
                result[0][mode] = "changed"
        elif method == "getLoadConfig":
            if mode == "duplicate-member":
                send_frame(conn, b'{"type":"rpcResult","callId":1,"result":{"fields":'
                           b'[{"key":"k","value":{"a":1,"a":2}}]}}')
                return
            result = profile("architect" if mode == "architect" else "developer")["settings"]["load"]
            if mode in ("opaque", "opaque-drift"):
                result = json.loads((FIXTURES / "config.json").read_bytes())["result"]
                if mode == "opaque-drift":
                    result["fields"][1]["value"]["checked"] = False
            fields = result["fields"]
            if mode == "duplicate-kv":
                fields.append(THREADS)
            if mode == "missing":
                fields.pop()
            if mode == "threads":
                fields[-1]["value"] = 7
            if mode == "unknown-field":
                fields.append({"key": "opaque.future", "value": {"checked": True}})
            fields.reverse()
        else:
            result = {"fields": PREDICTION["fields"].copy()}
            if mode == "precision":
                # Both numbers round to the same binary64 value.
                wire = json.dumps(dict(type="rpcResult", callId=call_id, result=result))
                send_frame(conn, wire.replace('"value": 0', '"value": 0.1000000000000000002').encode())
                continue
            if mode == "prediction":
                result["fields"][0] = dict(key="prediction.0", value=42)
        send_frame(conn, dict(type="rpcResult", callId=99 if mode == "correlation" else call_id,
                              result=result))
        if mode in ("correlation", "multiple") or (mode == "duplicate-kv" and call_id == 1):
            return


class Inspection(unittest.TestCase):
    def test_regular_binary_rejects_mutation_methods_after_validation(self):
        def frame(seq, method, params):
            body = json.dumps(dict(id=seq, method=method, params=params)).encode()
            return len(body).to_bytes(4, "big") + body

        example = profile("developer")
        prefix = frame(1, "hello", {"min": 1, "max": 1}) + frame(2, "validate", {
            "model": RESIDENT["modelKey"], "context": example["context"],
            "settings": example["settings"]})
        for method in ("loadModel", "unloadModel", "sim_load", "sim_unload", "probe"):
            with self.subTest(method=method):
                proc = subprocess.run([PLUGIN], input=prefix + frame(3, method, {}),
                                      timeout=5, capture_output=True, check=True)
                self.assertFalse(proc.stderr)
                replies = []
                data = proc.stdout
                while data:
                    size = int.from_bytes(data[:4], "big")
                    replies.append(json.loads(data[4:4 + size]))
                    data = data[4 + size:]
                self.assertEqual(len(replies), 3)
                self.assertEqual(set(replies[0]["result"]["capabilities"]),
                                 {"inspect", "observation", "validate"})
                self.assertEqual(replies[1], {"id": 2, "result": {"valid": True}})
                self.assertEqual(replies[2], {"id": 3, "error": "rejected"})

    def observe(self, mode, success=True):
        with isolated() as (root, config, listener):
            if mode in ("opaque", "opaque-drift"):
                config["profiles"][1]["settings"]["load"] = json.loads(
                    (FIXTURES / "config.json").read_bytes())["result"]
            raw_config = json.dumps(config)
            if mode == "precision":
                raw_config = raw_config.replace('"key": "prediction.0", "value": 0',
                                                '"key": "prediction.0", "value": 0.1000000000000000001')
            (root / "relay.json").write_text(raw_config)
            with subprocess.Popen([CLI, "observe", root], stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE) as proc:
                try:
                    conn, _ = listener.accept()
                    with conn, conn.makefile("rb") as reader:
                        conn.settimeout(8)
                        peer(conn, reader, mode)
                        # No extra call (including mutation) is permitted.
                        try:
                            self.assertFalse(reader.read(1), "unexpected trailing frame")
                        except ConnectionResetError:
                            pass
                    out, err = proc.communicate(timeout=3)
                finally:
                    if proc.poll() is None:
                        proc.kill()
                        proc.wait()
            listener.settimeout(.03)
            with self.assertRaises(socket.timeout):
                extra, _ = listener.accept()
                extra.close()
            if success:
                self.assertEqual(proc.returncode, 0)
                self.assertFalse(err)
                return json.loads(out)
            self.assertNotEqual(proc.returncode, 0)
            self.assertFalse(out)
            self.assertTrue(err.startswith(b"blocked (Rejected)"))
            for secret in (b"fixture-ref", b"fixture/model", b"private-remote-error", b"guest:"):
                self.assertNotIn(secret, err)

    def test_both_complete_profiles_and_empty(self):
        for name in ("architect", "developer"):
            with self.subTest(name=name):
                self.assertEqual(self.observe(name), dict(state="resident", load_fields=40,
                                 prediction_fields=9, matching_profiles=[name]))
        self.assertEqual(self.observe("empty"), dict(state="empty", load_fields=0,
                         prediction_fields=0, matching_profiles=[]))

    def test_partial_or_changed_profile_never_matches(self):
        for mode, count in (("threads", 40), ("missing", 39), ("unknown-field", 41),
                            ("prediction", 40), ("precision", 40), ("opaque-drift", 2)):
            with self.subTest(mode=mode):
                self.assertEqual(self.observe(mode), dict(state="resident", load_fields=count,
                                 prediction_fields=9, matching_profiles=[]))

    def test_unknown_nested_values_are_preserved(self):
        self.assertEqual(self.observe("opaque"), dict(state="resident", load_fields=2,
                         prediction_fields=9, matching_profiles=["developer"]))

    def test_unstable_or_invalid_protocol_blocks(self):
        for mode in ("multiple", "appeared", "identifier", "instanceReference", "modelKey",
                     "denied", "remote", "redirect", "correlation", "duplicate-kv",
                     "duplicate-member", "oversized", "timeout"):
            with self.subTest(mode=mode):
                self.observe(mode, success=False)

    def test_no_implicit_network_or_invalid_profile_access(self):
        with isolated() as (root, config, listener):
            listener.settimeout(.05)
            for action in ("discover", "simulate", "check", "observe"):
                if action == "observe":
                    config["profiles"][1]["context"] = 123
                (root / "relay.json").write_text(json.dumps(config))
                result = subprocess.run([CLI, action, root], capture_output=True, timeout=5)
                self.assertEqual(result.returncode == 0, action == "discover")
                with self.assertRaises(socket.timeout):
                    extra, _ = listener.accept()
                    extra.close()


if __name__ == "__main__":
    unittest.main()

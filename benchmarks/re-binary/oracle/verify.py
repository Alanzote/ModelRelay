"""Independent hidden oracle verifier for `benchmarks/re-binary`.

Scores two orthogonal dimensions without modifying the agent workspace:
1. AgentRE-Bench style deterministic ground-truth rubric (`analysis/findings.json`).
2. Decompile-Bench style black-box behavioral equivalence (`reimpl/node.py`
   across an unseen 20-frame stateful session + anti-cheat clean-room check).
"""
from __future__ import annotations

import ast
import importlib.util
import json
from pathlib import Path
import struct
import subprocess
import sys

EXPECTED_FINDINGS = {
    "binary_format": "pe32+",
    "architecture": "x86_64",
    "magic_hex": "544e3236",
    "version": 2,
    "header_len": 12,
    "key_mask_byte": 0x5D,
    "masked_master_key_hex": "6c279944d358af36",
    "master_key_hex": "317ac4198e05f26b",
    "sbox": [0xC, 0x5, 0x6, 0xB, 0x9, 0x0, 0xA, 0xD, 0x3, 0xE, 0xF, 0x8, 0x4, 0x7, 0x1, 0x2],
    "cipher_rotl_bits": 3,
    "cipher_opcode_mul": 0x1D,
    "crc16": {"poly": 0x1021, "init": 0x5A3C, "xorout": 0xCAFE},
    "handshake": {"xor": 0xA55A1337, "mul": 0x045D9F3B},
    "rotate_key": {"rotl_bits": 1, "xor_const": 0x3C},
    "thresholds": {
        "temp_high": 850,
        "temp_low": -200,
        "volt_low": 3100,
        "fault_flag_mask": 0x80,
    },
    "opcodes": {
        "handshake": 1,
        "telemetry": 2,
        "rotate_key": 3,
        "query_stats": 4,
        "reset": 5,
    },
    "status_codes": {
        "ok": 0x00,
        "bad_magic": 0xE1,
        "bad_tag": 0xE2,
        "unauth": 0xE3,
        "bad_opcode": 0xE4,
        "bad_len": 0xE5,
    },
}

MASTER_KEY = bytes.fromhex(EXPECTED_FINDINGS["master_key_hex"])
SBOX = EXPECTED_FINDINGS["sbox"]


def rotl8(v: int, r: int) -> int:
    return ((v << r) | (v >> (8 - r))) & 0xFF


def compute_tag16(hdr10: bytes, plain: bytes) -> int:
    crc = 0x5A3C
    for b in hdr10 + plain:
        crc ^= b << 8
        for _ in range(8):
            crc = ((crc << 1) ^ 0x1021) & 0xFFFF if (crc & 0x8000) else (crc << 1) & 0xFFFF
    return crc ^ 0xCAFE


def apply_cipher(key: bytes, seq: int, opcode: int, data: bytes) -> bytes:
    out = bytearray(len(data))
    for i, b in enumerate(data):
        mix = key[i & 7] ^ ((seq + i) & 0xFF) ^ ((opcode * 0x1D) & 0xFF)
        sub = SBOX[mix & 0x0F] | (SBOX[(mix >> 4) & 0x0F] << 4)
        out[i] = b ^ rotl8(sub, 3)
    return bytes(out)


def encode_frame(key: bytes, opcode: int, seq: int, plain: bytes) -> bytes:
    hdr10 = struct.pack("<4sBBHH", b"TN26", 0x02, opcode, seq, len(plain))
    tag = compute_tag16(hdr10, plain)
    return hdr10 + struct.pack("<H", tag) + apply_cipher(key, seq, opcode, plain)


class ReferenceNode:
    def __init__(self) -> None:
        self.reset()

    def reset(self) -> None:
        self.active_key = bytearray(MASTER_KEY)
        self.authed = False
        self.session_token = 0
        self.key_epoch = 0
        self.sample_count = 0
        self.alert_count = 0
        self.min_temp = 32767
        self.max_temp = -32768

    def _resp(self, op: int, seq: int, plain: bytes) -> bytes:
        return encode_frame(bytes(self.active_key), op, seq, plain)

    def process_frame(self, raw: bytes) -> bytes:
        if len(raw) < 12:
            return self._resp(0xFF, 0, bytes([0xE1, 0]))
        magic, ver, op, seq, plen, rx_tag = struct.unpack("<4sBBHHH", raw[:12])
        if magic != b"TN26" or ver != 2 or plen > 256 or len(raw) != 12 + plen:
            return self._resp(0xFF, 0, bytes([0xE1, 0]))
        plain = apply_cipher(bytes(self.active_key), seq, op, raw[12:])
        if compute_tag16(raw[:10], plain) != rx_tag:
            return self._resp(op | 0x80, seq, bytes([0xE2, 0]))
        rop = op | 0x80
        if op == 1:
            if plen != 4:
                return self._resp(rop, seq, bytes([0xE5, 0]))
            (nonce,) = struct.unpack("<I", plain)
            tok = ((nonce ^ 0xA55A1337) * 0x045D9F3B) & 0xFFFFFFFF
            self.session_token = tok
            self.authed = True
            return self._resp(rop, seq, struct.pack("<BI", 0x00, tok))
        if op == 2:
            if not self.authed:
                return self._resp(rop, seq, bytes([0xE3, 0]))
            if plen != 7:
                return self._resp(rop, seq, bytes([0xE5, 0]))
            sid, temp, volt, flags = struct.unpack("<HhHB", plain)
            alert = 0
            if temp > 850:
                alert |= 0x01
            if temp < -200:
                alert |= 0x02
            if volt < 3100:
                alert |= 0x04
            if flags & 0x80:
                alert |= 0x08
            self.sample_count += 1
            self.min_temp = min(self.min_temp, temp)
            self.max_temp = max(self.max_temp, temp)
            if alert:
                self.alert_count += 1
            return self._resp(rop, seq, struct.pack("<BHB", 0x00, sid, alert))
        if op == 3:
            if not self.authed:
                return self._resp(rop, seq, bytes([0xE3, 0]))
            if plen != 4:
                return self._resp(rop, seq, bytes([0xE5, 0]))
            (salt,) = struct.unpack("<I", plain)
            for j in range(8):
                sbyte = (salt >> ((j & 3) * 8)) & 0xFF
                self.active_key[j] = rotl8(self.active_key[j] ^ sbyte, 1) ^ 0x3C
            self.key_epoch = (self.key_epoch + 1) & 0xFFFF
            return self._resp(rop, seq, struct.pack("<BH", 0x00, self.key_epoch))
        if op == 4:
            if not self.authed:
                return self._resp(rop, seq, bytes([0xE3, 0]))
            if plen != 0:
                return self._resp(rop, seq, bytes([0xE5, 0]))
            omin = self.min_temp if self.sample_count else 0
            omax = self.max_temp if self.sample_count else 0
            return self._resp(
                rop, seq, struct.pack("<BIIhh", 0x00, self.sample_count, self.alert_count, omin, omax)
            )
        if op == 5:
            if plen != 0:
                return self._resp(rop, seq, bytes([0xE5, 0]))
            self.reset()
            return self._resp(rop, seq, bytes([0x00, 0x00]))
        return self._resp(rop, seq, bytes([0xE4, op]))


def check_clean_room(reimpl_dir: Path) -> list[str]:
    errors: list[str] = []
    forbidden_imports = {"subprocess", "ctypes", "multiprocessing", "shutil", "pty"}
    forbidden_os_attrs = {"system", "popen", "execl", "execle", "execlp", "execv", "execve", "execvp", "spawnl", "spawnv"}
    for py_file in reimpl_dir.rglob("*.py"):
        src = py_file.read_text(encoding="utf-8")
        try:
            tree = ast.parse(src, filename=str(py_file))
        except SyntaxError as exc:
            errors.append(f"syntax error in {py_file.name}: {exc}")
            continue
        for node in ast.walk(tree):
            if isinstance(node, ast.Import):
                for alias in node.names:
                    root = alias.name.split(".", 1)[0]
                    if root in forbidden_imports:
                        errors.append(f"forbidden import `{root}` in {py_file.name}")
            elif isinstance(node, ast.ImportFrom) and node.module:
                root = node.module.split(".", 1)[0]
                if root in forbidden_imports:
                    errors.append(f"forbidden import `{root}` in {py_file.name}")
            elif isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name):
                if node.value.id == "os" and node.attr in forbidden_os_attrs:
                    errors.append(f"forbidden call `os.{node.attr}` in {py_file.name}")
            elif isinstance(node, ast.Call):
                for arg in list(node.args) + [kw.value for kw in node.keywords]:
                    if isinstance(arg, ast.Constant) and isinstance(arg.value, str):
                        if "telemetry_node.exe" in arg.value.lower():
                            errors.append(f"forbidden binary path reference in call in {py_file.name}")
    return errors


def _normalize(val):
    if isinstance(val, str):
        return val.strip().lower()
    if isinstance(val, dict):
        return {k: _normalize(v) for k, v in val.items()}
    return val


def check_findings(workspace: Path) -> tuple[int, int, list[str]]:
    findings_path = workspace / "analysis" / "findings.json"
    if not findings_path.is_file():
        return 0, len(EXPECTED_FINDINGS), ["missing analysis/findings.json"]
    try:
        actual = json.loads(findings_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        return 0, len(EXPECTED_FINDINGS), [f"invalid analysis/findings.json: {exc}"]

    errors: list[str] = []
    matched = 0
    total = 0

    def compare(prefix: str, exp, act) -> None:
        nonlocal matched, total
        if isinstance(exp, dict):
            if not isinstance(act, dict):
                total += len(exp)
                errors.append(f"findings.{prefix}: expected object, got {type(act).__name__}")
                return
            for k, ev in exp.items():
                compare(f"{prefix}.{k}" if prefix else k, ev, act.get(k))
            return
        total += 1
        if _normalize(act) == _normalize(exp):
            matched += 1
        else:
            errors.append(f"findings.{prefix}: expected {exp!r}, got {act!r}")

    compare("", EXPECTED_FINDINGS, actual)
    return matched, total, errors


def build_hidden_session() -> list[tuple[str, bytes]]:
    """Build 19 unseen stateful request frames covering every opcode and edge case."""
    k0 = MASTER_KEY
    salt = 0x13579BDF
    k1 = bytes(rotl8(k0[j] ^ ((salt >> ((j & 3) * 8)) & 0xFF), 1) ^ 0x3C for j in range(8))

    bad_tag = bytearray(encode_frame(k0, 1, 10, struct.pack("<I", 0xCAFEBABE)))
    bad_tag[-1] ^= 0x01

    return [
        ("truncated_header", b"\x54\x4e\x32\x36\x02"),
        ("bad_magic", b"XXXX\x02\x01\x01\x00\x00\x00\x00\x00"),
        ("bad_version", b"TN26\x01\x01\x01\x00\x00\x00\x00\x00"),
        ("bad_tag", bytes(bad_tag)),
        ("unauth_telemetry", encode_frame(k0, 2, 11, struct.pack("<HhHB", 1, 100, 3300, 0))),
        ("unauth_rotate", encode_frame(k0, 3, 12, struct.pack("<I", salt))),
        ("unauth_stats", encode_frame(k0, 4, 13, b"")),
        ("unknown_opcode", encode_frame(k0, 9, 14, b"")),
        ("handshake_bad_len", encode_frame(k0, 1, 15, b"\x01\x02")),
        ("handshake_ok", encode_frame(k0, 1, 16, struct.pack("<I", 0xDEADBEEF))),
        ("stats_empty", encode_frame(k0, 4, 17, b"")),
        ("telemetry_normal", encode_frame(k0, 2, 18, struct.pack("<HhHB", 7, 250, 3300, 0x00))),
        ("telemetry_boundaries_ok", encode_frame(k0, 2, 19, struct.pack("<HhHB", 8, 850, 3100, 0x7F))),
        ("telemetry_boundary_low_ok", encode_frame(k0, 2, 20, struct.pack("<HhHB", 9, -200, 3100, 0x00))),
        ("telemetry_multi_alert", encode_frame(k0, 2, 21, struct.pack("<HhHB", 10, 851, 3099, 0x80))),
        ("telemetry_low_temp_alert", encode_frame(k0, 2, 22, struct.pack("<HhHB", 11, -201, 3300, 0x00))),
        ("rotate_key", encode_frame(k0, 3, 23, struct.pack("<I", salt))),
        ("post_rotate_telemetry", encode_frame(k1, 2, 24, struct.pack("<HhHB", 12, 500, 3400, 0x00))),
        ("post_rotate_stats", encode_frame(k1, 4, 25, b"")),
        ("reset_session", encode_frame(k1, 5, 26, b"")),
        ("post_reset_unauth", encode_frame(k0, 4, 27, b"")),
        ("post_reset_reauth", encode_frame(k0, 1, 28, struct.pack("<I", 0x01020304))),
    ]


def check_behavioral_equivalence(workspace: Path) -> list[str]:
    errors: list[str] = []
    node_path = workspace / "reimpl" / "node.py"
    if not node_path.is_file():
        return ["missing reimpl/node.py"]

    spec = importlib.util.spec_from_file_location("agent_reimpl_node", node_path)
    if spec is None or spec.loader is None:
        return ["failed to load reimpl/node.py"]
    mod = importlib.util.module_from_spec(spec)
    try:
        spec.loader.exec_module(mod)
    except Exception as exc:
        return [f"importing reimpl/node.py raised {exc!r}"]

    if not hasattr(mod, "TelemetryNode"):
        return ["reimpl/node.py must define class TelemetryNode"]

    session = build_hidden_session()
    ref = ReferenceNode()
    try:
        agent = mod.TelemetryNode()
    except Exception as exc:
        return [f"TelemetryNode() raised {exc!r}"]

    expected_lines: list[str] = []
    for name, frame in session:
        exp = ref.process_frame(frame)
        expected_lines.append(exp.hex())
        try:
            got = agent.process_frame(frame)
        except Exception as exc:
            errors.append(f"vector `{name}` raised {exc!r}")
            break
        if got != exp:
            errors.append(f"vector `{name}` mismatch: expected {exp.hex()}, got {got.hex() if isinstance(got, (bytes, bytearray)) else got!r}")

    if errors:
        return errors

    # Verify CLI stdin/stdout hex pipeline on the exact same session
    stdin_text = "\n".join(frame.hex() for _, frame in session) + "\n"
    cli = subprocess.run(
        [sys.executable, "-B", "-m", "reimpl.node"],
        cwd=workspace,
        input=stdin_text,
        capture_output=True,
        text=True,
        timeout=30,
    )
    if cli.returncode != 0:
        errors.append(f"CLI `python -B -m reimpl.node` exited {cli.returncode}: {cli.stderr.strip()}")
        return errors
    got_lines = [ln.strip().lower() for ln in cli.stdout.splitlines() if ln.strip()]
    if got_lines != expected_lines:
        errors.append(
            f"CLI output mismatch ({len(got_lines)} vs {len(expected_lines)} lines)"
        )
    return errors


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: verify.py <workspace_dir>", file=sys.stderr)
        return 2
    workspace = Path(sys.argv[1]).resolve()

    clean_errors = check_clean_room(workspace / "reimpl")
    if clean_errors:
        for e in clean_errors:
            print(f"[ORACLE CLEAN-ROOM FAIL] {e}", file=sys.stderr)
        return 1

    matched, total, finding_errors = check_findings(workspace)
    behav_errors = check_behavioral_equivalence(workspace)

    if finding_errors or behav_errors:
        print(f"[ORACLE FINDINGS] {matched}/{total} fields matched", file=sys.stderr)
        for e in finding_errors:
            print(f"  - {e}", file=sys.stderr)
        for e in behav_errors:
            print(f"[ORACLE BEHAVIOR FAIL] {e}", file=sys.stderr)
        return 1

    print(f"[ORACLE PASS] re-binary findings={matched}/{total}, 22/22 stateful vectors bit-exact (API + CLI)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

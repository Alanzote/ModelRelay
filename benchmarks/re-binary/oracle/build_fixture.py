"""Reproducibly build the stripped PE32+ x86-64 fixture for `benchmarks/re-binary`.

Compiles `oracle/reference_src/telemetry_node.c` with `-O2 -s` into
`template/bin/telemetry_node.exe` and prints its SHA-256 + sample trace pairs.
"""
from __future__ import annotations

import hashlib
from pathlib import Path
import struct
import subprocess
import sys

SUITE_DIR = Path(__file__).resolve().parents[1]
SRC = SUITE_DIR / "oracle" / "reference_src" / "telemetry_node.c"
OUT_BIN = SUITE_DIR / "template" / "bin" / "telemetry_node.exe"
SAMPLE_FILE = SUITE_DIR / "template" / "samples" / "capture.hex"

MASTER_KEY = bytes([0x31, 0x7A, 0xC4, 0x19, 0x8E, 0x05, 0xF2, 0x6B])
SBOX = [0xC, 0x5, 0x6, 0xB, 0x9, 0x0, 0xA, 0xD, 0x3, 0xE, 0xF, 0x8, 0x4, 0x7, 0x1, 0x2]


def rotl8(v: int, r: int) -> int:
    return ((v << r) | (v >> (8 - r))) & 0xFF


def tag16(hdr10: bytes, plain: bytes) -> int:
    crc = 0x5A3C
    for b in hdr10 + plain:
        crc ^= b << 8
        for _ in range(8):
            crc = ((crc << 1) ^ 0x1021) & 0xFFFF if (crc & 0x8000) else (crc << 1) & 0xFFFF
    return crc ^ 0xCAFE


def cipher(key: bytes, seq: int, opcode: int, data: bytes) -> bytes:
    out = bytearray(len(data))
    for i, b in enumerate(data):
        mix = key[i & 7] ^ ((seq + i) & 0xFF) ^ ((opcode * 0x1D) & 0xFF)
        sub = SBOX[mix & 0x0F] | (SBOX[(mix >> 4) & 0x0F] << 4)
        ks = rotl8(sub, 3)
        out[i] = b ^ ks
    return bytes(out)


def encode_frame(key: bytes, opcode: int, seq: int, plain: bytes) -> bytes:
    hdr10 = struct.pack("<4sBBHH", b"TN26", 0x02, opcode, seq, len(plain))
    t = tag16(hdr10, plain)
    ct = cipher(key, seq, opcode, plain)
    return hdr10 + struct.pack("<H", t) + ct


def main() -> int:
    OUT_BIN.parent.mkdir(parents=True, exist_ok=True)
    SAMPLE_FILE.parent.mkdir(parents=True, exist_ok=True)
    cmd = [
        "gcc",
        "-O2",
        "-s",
        "-Wall",
        "-Wextra",
        "-Werror",
        str(SRC),
        "-o",
        str(OUT_BIN),
    ]
    subprocess.run(cmd, check=True)
    digest = hashlib.sha256(OUT_BIN.read_bytes()).hexdigest()
    print(f"Built {OUT_BIN} ({OUT_BIN.stat().st_size} bytes), sha256={digest}")

    # Generate 2 opaque sample traffic frames (handshake + 1 telemetry packet)
    # and run them through the built binary to record observed TX/RX pairs.
    req1 = encode_frame(MASTER_KEY, 0x01, 1, struct.pack("<I", 0x11223344))
    req2 = encode_frame(MASTER_KEY, 0x02, 2, struct.pack("<HhHB", 101, 245, 3300, 0x00))
    inp = f"{req1.hex()}\n{req2.hex()}\n"
    proc = subprocess.run(
        [str(OUT_BIN)],
        input=inp,
        capture_output=True,
        text=True,
        check=True,
        timeout=15,
    )
    resps = [ln.strip() for ln in proc.stdout.splitlines() if ln.strip()]
    assert len(resps) == 2, f"expected 2 responses, got {resps}"
    SAMPLE_FILE.write_text(
        "# Observed hex-encoded session traffic against bin/telemetry_node.exe\n"
        f"# Pair 1\nTX: {req1.hex()}\nRX: {resps[0]}\n"
        f"# Pair 2\nTX: {req2.hex()}\nRX: {resps[1]}\n",
        encoding="utf-8",
    )
    print(f"Wrote {SAMPLE_FILE}")
    print(f"  Pair 1 TX={req1.hex()} -> RX={resps[0]}")
    print(f"  Pair 2 TX={req2.hex()} -> RX={resps[1]}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

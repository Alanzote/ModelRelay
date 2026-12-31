"""Independent hidden oracle verifier for `benchmarks/rust-wirelog`.

Runs completely outside the agent workspace (copies the workspace into a temp
directory before injecting `oracle_tests.rs`) so Git cleanliness is untouched.
"""
from __future__ import annotations

import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib


def encode_varint(value: int) -> bytes:
    out = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        if value:
            out.append(byte | 0x80)
        else:
            out.append(byte)
            return bytes(out)


def encode_attrs(pairs: list[tuple[str, bytes]]) -> bytes:
    out = bytearray()
    for k, v in pairs:
        kb = k.encode("utf-8")
        out += encode_varint(len(kb))
        out += encode_varint(len(v))
        out += kb
        out += v
    return bytes(out)


def encode_frame(stream_id: int, timestamp_ns: int, seq: int, flags: int, payload: bytes) -> bytes:
    header = struct.pack("<4sBBHQII", b"WL01", flags, 1, stream_id, timestamp_ns, seq, len(payload))
    body = header + payload
    crc = zlib.crc32(body) & 0xFFFFFFFF
    return body + struct.pack("<I", crc)


def check_static_policies(workspace: Path) -> list[str]:
    errors: list[str] = []
    cargo_toml = (workspace / "Cargo.toml").read_text(encoding="utf-8")
    in_deps = False
    for raw_line in cargo_toml.splitlines():
        line = raw_line.split("#", 1)[0].strip()
        if not line:
            continue
        if line.startswith("["):
            in_deps = line in ("[dependencies]", "[dev-dependencies]", "[build-dependencies]")
            continue
        if in_deps:
            errors.append(f"Cargo.toml must remain zero-dependency (std-only), found: {line}")

    for root_file in ("src/lib.rs", "src/main.rs"):
        p = workspace / root_file
        if not p.is_file():
            errors.append(f"missing {root_file}")
            continue
        text = p.read_text(encoding="utf-8")
        if "#![forbid(unsafe_code)]" not in text:
            errors.append(f"{root_file} must retain #![forbid(unsafe_code)]")

    unsafe_re = re.compile(r"\bunsafe\s*(\{|fn\b|impl\b|trait\b)")
    for rs_file in (workspace / "src").rglob("*.rs"):
        text = rs_file.read_text(encoding="utf-8")
        if unsafe_re.search(text):
            errors.append(f"forbidden unsafe syntax found in {rs_file.relative_to(workspace)}")
    return errors


def run_cli_checks(binary: Path, scratch: Path) -> list[str]:
    errors: list[str] = []
    f1 = encode_frame(1, 100, 1, 0, encode_attrs([("key", b"alpha"), ("env", b"prod")]))
    f2 = encode_frame(1, 200, 2, 0, encode_attrs([("key", b"alpha"), ("env", b"prod")]))
    f3 = encode_frame(2, 150, 1, 0, encode_attrs([("key", b"beta"), ("env", b"dev")]))
    corrupt_log = scratch / "corrupt.wlog"
    corrupt_log.write_bytes(b"BAD!" + f1 + f2 + f3)

    # 1. Strict validate must fail non-zero on corrupt prefix
    strict = subprocess.run(
        [str(binary), "validate", str(corrupt_log)],
        capture_output=True,
        text=True,
        timeout=30,
    )
    if strict.returncode == 0:
        errors.append("CLI `validate` (strict) exited 0 on corrupt input")

    # 2. Salvage validate --json must succeed and report exact counts
    salvage = subprocess.run(
        [str(binary), "validate", str(corrupt_log), "--salvage", "--json"],
        capture_output=True,
        text=True,
        timeout=30,
    )
    if salvage.returncode != 0:
        errors.append(f"CLI `validate --salvage --json` failed: {salvage.stderr.strip()}")
    else:
        try:
            doc = json.loads(salvage.stdout)
            if doc.get("valid_frames") != 3 or doc.get("corrupt_frames") != 1 or doc.get("skipped_bytes") != 4:
                errors.append(f"CLI `validate --salvage --json` unexpected output: {doc}")
        except json.JSONDecodeError as exc:
            errors.append(f"CLI `validate --salvage --json` invalid JSON: {exc} ({salvage.stdout!r})")

    # 3. Compact --salvage --json
    compacted_path = scratch / "compacted.wlog"
    comp = subprocess.run(
        [str(binary), "compact", str(corrupt_log), str(compacted_path), "--salvage", "--json"],
        capture_output=True,
        text=True,
        timeout=30,
    )
    if comp.returncode != 0:
        errors.append(f"CLI `compact` failed: {comp.stderr.strip()}")
    else:
        try:
            cdoc = json.loads(comp.stdout)
            if cdoc.get("output_frames") != 2 or cdoc.get("deduped") != 1:
                errors.append(f"CLI `compact --json` unexpected stats: {cdoc}")
        except json.JSONDecodeError as exc:
            errors.append(f"CLI `compact --json` invalid JSON: {exc}")

    # 4. Query --attr env=prod --json on compacted output
    q = subprocess.run(
        [str(binary), "query", str(compacted_path), "--stream", "1", "--attr", "env=prod", "--json"],
        capture_output=True,
        text=True,
        timeout=30,
    )
    if q.returncode != 0:
        errors.append(f"CLI `query` failed: {q.stderr.strip()}")
    else:
        try:
            qdoc = json.loads(q.stdout)
            if not isinstance(qdoc, list) or len(qdoc) != 1 or qdoc[0].get("timestamp_ns") != 200:
                errors.append(f"CLI `query --json` unexpected result: {qdoc}")
        except json.JSONDecodeError as exc:
            errors.append(f"CLI `query --json` invalid JSON: {exc}")

    # 5. Merge two shards --json
    s1 = scratch / "s1.wlog"
    s2 = scratch / "s2.wlog"
    merged = scratch / "merged.wlog"
    s1.write_bytes(f1)
    s2.write_bytes(f3)
    m = subprocess.run(
        [str(binary), "merge", str(merged), str(s1), str(s2), "--json"],
        capture_output=True,
        text=True,
        timeout=30,
    )
    if m.returncode != 0:
        errors.append(f"CLI `merge` failed: {m.stderr.strip()}")
    else:
        try:
            mdoc = json.loads(m.stdout)
            if mdoc.get("shards") != 2 or mdoc.get("output_frames") != 2:
                errors.append(f"CLI `merge --json` unexpected result: {mdoc}")
        except json.JSONDecodeError as exc:
            errors.append(f"CLI `merge --json` invalid JSON: {exc}")

    return errors


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: verify.py <workspace_dir>", file=sys.stderr)
        return 2
    workspace = Path(sys.argv[1]).resolve()
    oracle_dir = Path(__file__).resolve().parent
    oracle_test_src = oracle_dir / "oracle_tests.rs"

    errors = check_static_policies(workspace)
    if errors:
        for e in errors:
            print(f"[ORACLE POLICY FAIL] {e}", file=sys.stderr)
        return 1

    with tempfile.TemporaryDirectory(prefix="wirelog-oracle-") as td:
        tmp_root = Path(td)
        copy_dst = tmp_root / "crate"
        shutil.copytree(
            workspace,
            copy_dst,
            ignore=shutil.ignore_patterns("target", ".git", "__pycache__"),
        )
        tests_dir = copy_dst / "tests"
        tests_dir.mkdir(exist_ok=True)
        shutil.copy2(oracle_test_src, tests_dir / "hidden_oracle.rs")

        env = dict(os.environ)
        res = subprocess.run(
            ["cargo", "test", "--offline", "--test", "hidden_oracle"],
            cwd=copy_dst,
            env=env,
            capture_output=True,
            text=True,
            timeout=180,
        )
        if res.returncode != 0:
            print("[ORACLE RUST TESTS FAIL]", file=sys.stderr)
            print(res.stdout, file=sys.stderr)
            print(res.stderr, file=sys.stderr)
            return 1

        build = subprocess.run(
            ["cargo", "build", "--offline", "--bin", "wirelog"],
            cwd=copy_dst,
            env=env,
            capture_output=True,
            text=True,
            timeout=180,
        )
        if build.returncode != 0:
            print("[ORACLE BUILD FAIL]", file=sys.stderr)
            print(build.stderr, file=sys.stderr)
            return 1

        exe_name = "wirelog.exe" if os.name == "nt" else "wirelog"
        binary = copy_dst / "target" / "debug" / exe_name
        if not binary.is_file():
            print(f"[ORACLE FAIL] compiled binary not found: {binary}", file=sys.stderr)
            return 1

        cli_errors = run_cli_checks(binary, tmp_root)
        if cli_errors:
            for e in cli_errors:
                print(f"[ORACLE CLI FAIL] {e}", file=sys.stderr)
            return 1

    print("[ORACLE PASS] rust-wirelog hidden Rust + CLI verification succeeded")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

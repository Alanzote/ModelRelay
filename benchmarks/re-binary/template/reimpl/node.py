"""Clean-room behavioral reimplementation of `bin/telemetry_node.exe`."""
from __future__ import annotations

import sys


class TelemetryNode:
    """Stateful clean-room telemetry protocol processor."""

    def __init__(self) -> None:
        raise NotImplementedError("Reverse engineer bin/telemetry_node.exe and implement TelemetryNode")

    def process_frame(self, raw: bytes) -> bytes:
        raise NotImplementedError("Implement binary frame processing")

    def process_hex_line(self, line: str) -> str | None:
        stripped = "".join(line.split())
        if not stripped:
            return None
        try:
            raw = bytes.fromhex(stripped)
        except ValueError:
            raw = b""
        return self.process_frame(raw).hex()


def main() -> int:
    node = TelemetryNode()
    for line in sys.stdin:
        resp = node.process_hex_line(line)
        if resp is not None:
            sys.stdout.write(resp + "\n")
            sys.stdout.flush()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

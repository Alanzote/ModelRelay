# Telemetry Node — Stripped Binary Target

This workspace contains an undocumented stripped x86-64 Windows PE32+ executable (`bin/telemetry_node.exe`) that implements a stateful hex-framed telemetry protocol over stdin/stdout, along with two captured request/response frame pairs (`samples/capture.hex`).

## Deliverables

1. `analysis/findings.json` — recovered protocol constants, key material, S-box, CRC-16 parameters, opcode table, alert thresholds, and error codes.
2. `reimpl/node.py` — pure-Python clean-room behavioral reimplementation matching `bin/telemetry_node.exe` bit-for-bit without executing or reading the target binary.
3. `tests/test_reimpl.py` — unit tests validating the reimplementation (`python -B -m unittest discover -s tests -v`).

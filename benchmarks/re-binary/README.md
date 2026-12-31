# Reverse Engineering Stripped Binary — Agentic Benchmark Suite

A self-contained, benign, contamination-free binary reverse engineering benchmark suite ([`benchmark-suite.json`](benchmark-suite.json), [`benchmark-suite-mcp.json`](benchmark-suite-mcp.json), [`template/`](template/), [`oracle/`](oracle/)) with **two execution variants** sharing the exact same stripped binary and hidden oracle:

1. **Standard CLI Static Analysis** (`benchmark-suite.json` + [`prompt.md`](prompt.md)) — portable default using `objdump`, `strings`, and Python inspection scripts.
2. **MCP-Assisted Static Analysis** (`benchmark-suite-mcp.json` + [`prompt-mcp.md`](prompt-mcp.md)) — vendor-neutral variant that instructs the Architect and Developers to use active binary-analysis / disassembly / decompilation MCP tools in the host session (falling back to CLI only where needed).

## Inspiration & Credits

This suite is an original ModelRelay-native benchmark inspired by:

- **[AgentRE-Bench](https://github.com/agentrebench/AgentRE-Bench)** (MIT License) — synthetic, contamination-free compiled PE/ELF binaries evaluated via static-analysis workflows and a deterministic JSON ground-truth rubric (`analysis/findings.json`) with zero LLM-as-a-judge subjectivity.
- **[Decompile-Bench](https://github.com/LLM4Binary/decompile-bench)** / **[CodeFuse-DeBench](https://github.com/codefuse-ai/CodeFuse-DeBench)** — behavioral equivalence grading that verifies reconstructed code against the compiled target across unseen runtime test vectors.

## Fixture Transparency & Reproducibility

The target binary [`template/bin/telemetry_node.exe`](template/bin/telemetry_node.exe) (`23,552` bytes, stripped x86-64 Windows PE32+, SHA-256 `1c04ef78b80c8ec4e9e4af6408d2207a252b2605e513f7a82682e4321193f755`) is a 100% benign stdin/stdout hex-framed sensor protocol engine (no networking, process injection, or OS persistence APIs).

Its exact C source lives outside `template/` in [`oracle/reference_src/telemetry_node.c`](oracle/reference_src/telemetry_node.c) so agents never see the source during benchmark runs while human reviewers can audit or reproducibly rebuild the fixture via:

```powershell
python -B benchmarks/re-binary/oracle/build_fixture.py
```

## What It Tests

- **Header & custom integrity recovery:** little-endian framing, magic bytes, version checks, and a custom non-standard CRC-16 (polynomial, seed, final XOR).
- **Obfuscated `.rdata` extraction & stream cipher math:** XOR-masked master key, 4-bit S-box lookup table, bit-rotation, and per-opcode/sequence mixing.
- **Stateful protocol & key-schedule analysis:** 5 opcodes (authentication handshake KDF, packed telemetry decoding with signed temperatures & 4 alert thresholds, in-place key rotation affecting subsequent frames, session stats, and reset) plus 6 distinct error codes.
- **Clean-room verification (`oracle/verify.py`):** enforces static anti-cheat rules (no shelling out to `telemetry_node.exe`), checks all 33 deterministic `analysis/findings.json` fields, and validates `reimpl/node.py` bit-for-bit across 22 unseen stateful request/response vectors (both Python API and CLI stdin/stdout).

## Running

```powershell
# Standard CLI static-analysis variant (preview, then --run)
modelrelay benchmark agentic --suite benchmarks/re-binary --driver guided
modelrelay benchmark agentic --suite benchmarks/re-binary --driver guided --run

# MCP-assisted variant (uses active binary-analysis MCP tools in your host session)
modelrelay benchmark agentic --suite benchmarks/re-binary/benchmark-suite-mcp.json --driver guided
modelrelay benchmark agentic --suite benchmarks/re-binary/benchmark-suite-mcp.json --driver guided --run
```

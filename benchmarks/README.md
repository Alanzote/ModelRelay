# ModelRelay Agentic Benchmark Suites

Declarative end-to-end agentic suites (`benchmark-suite.json`, `schema: 1`) executed inside isolated disposable Git workspaces via `modelrelay benchmark agentic`.

| Suite | Manifest | Domain | Verification | Inspired by |
| --- | --- | --- | --- | --- |
| **[`taskboard`](taskboard/README.md)** | [`taskboard/benchmark-suite.json`](taskboard/benchmark-suite.json) | Python CLI & DAG scheduling | `unittest` | Original ModelRelay workflow baseline |
| **[`rust-wirelog`](rust-wirelog/README.md)** | [`rust-wirelog/benchmark-suite.json`](rust-wirelog/benchmark-suite.json) | Zero-dependency Rust systems (`std`-only, `#![forbid(unsafe_code)]`) | `cargo clippy -D warnings`, `cargo test`, hidden Rust + CLI oracle | [Rust-SWE-bench](https://github.com/GhabiX/Rust-SWE-Bench), [Multi-SWE-bench](https://github.com/multi-swe-bench/multi-swe-bench), [CRUST-bench](https://github.com/anirudhkhatry/CRUST-bench) |
| **[`re-binary`](re-binary/README.md)** | [`re-binary/benchmark-suite.json`](re-binary/benchmark-suite.json) (CLI) & [`re-binary/benchmark-suite-mcp.json`](re-binary/benchmark-suite-mcp.json) (MCP) | Stripped x86-64 PE32+ static reverse engineering & clean-room reconstruction | `unittest`, hidden 33-field rubric + 22-vector behavioral oracle | [AgentRE-Bench](https://github.com/agentrebench/AgentRE-Bench) (MIT), [Decompile-Bench](https://github.com/LLM4Binary/decompile-bench) / [CodeFuse-DeBench](https://github.com/codefuse-ai/CodeFuse-DeBench) |

## Quick Usage

```powershell
# Preview any suite without executing (directory loads benchmark-suite.json; pass a file for alternate variants)
modelrelay benchmark agentic --suite benchmarks/taskboard --driver guided
modelrelay benchmark agentic --suite benchmarks/rust-wirelog --driver guided
modelrelay benchmark agentic --suite benchmarks/re-binary --driver guided
modelrelay benchmark agentic --suite benchmarks/re-binary/benchmark-suite-mcp.json --driver guided
```

Add `--run` to stage the disposable workspace, enable detailed diagnostics, run the suite, execute all workspace and hidden oracle checks, export diagnostics, and clean up. See [`docs/benchmarks.md`](../docs/benchmarks.md) for full CLI and Tray UI documentation.

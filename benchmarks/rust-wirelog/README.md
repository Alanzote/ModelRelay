# Rust Wirelog — Systems Engineering Agentic Benchmark Suite

A self-contained, zero-dependency (`std`-only, `#![forbid(unsafe_code)]`) Rust benchmark suite ([`benchmark-suite.json`](benchmark-suite.json), [`prompt.md`](prompt.md), [`template/`](template/), [`oracle/`](oracle/)) for evaluating local models and ModelRelay routing arms on realistic multi-module Rust systems engineering.

## Inspiration & Credits

This suite is an original ModelRelay-native benchmark inspired by the design principles of:

- **[Rust-SWE-bench](https://github.com/GhabiX/Rust-SWE-Bench)** (ICSE) — repository-level Rust engineering under strict borrow-checker, trait, and type-system semantics verified by `cargo test`.
- **[Multi-SWE-bench](https://github.com/multi-swe-bench/multi-swe-bench)** (NeurIPS) — multilingual issue-resolution evaluation extending agentic benchmarks beyond Python into compiled ecosystems like Rust.
- **[CRUST-bench](https://github.com/anirudhkhatry/CRUST-bench)** — safe, idiomatic, multi-file Rust verified against explicit public interfaces without `unsafe` workarounds.

Unlike Docker-heavy upstream harnesses, `rust-wirelog` runs **100% offline with zero external Cargo crates** and decomposes cleanly across ModelRelay's Architect → Coordinator → parallel Developer workflow.

## What It Tests

1. **Zero-copy parsing & lifetimes (`src/tlv.rs`, `src/parser.rs`):** unsigned LEB128 varint overflow rejection, fused `AttrIter<'a>` iterator over borrowed payload slices, overflow-safe `WL01` binary framing, IEEE CRC-32 validation, and byte-scanning `Salvage` recovery.
2. **Trait-based filtering & deterministic compaction (`src/compactor.rs`):** `dyn FrameFilter` composition, `(stream_id, key)` deduplication with `(timestamp_ns, seq)` and input-order tie-breaking, and tombstone semantics.
3. **Concurrency & k-way merge (`src/merge.rs`):** `std::thread::scope` parallel shard validation preserving shard order and `BinaryHeap`-based deterministic k-way merge.
4. **CLI & strict quality gates (`src/main.rs`):** `validate`, `compact`, `merge`, and `query` subcommands with `--json` output, `cargo clippy --offline --all-targets -- -D warnings`, and an unseen hidden oracle (`oracle/verify.py` + `oracle/oracle_tests.rs`) executed outside the staged Git workspace.

## Running

```powershell
# Preview workspace setup, rendered prompt, and checks (dry run)
modelrelay benchmark agentic --suite benchmarks/rust-wirelog --driver guided

# Run end-to-end against a running ModelRelay daemon
modelrelay benchmark agentic --suite benchmarks/rust-wirelog --driver guided --run
```

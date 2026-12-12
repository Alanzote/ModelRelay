# R04 · Rust feasibility assessment

**PARTIAL · 2026-12-12 · Rust checkpoint `e869921`.** Proceed with the offline core and independently compiled plugin fixture. Rust has demonstrated native discovery, exact lifecycle configuration and several HTTP exchanges on this machine. Unattended switching after lost ownership or ambiguous cancellation remains blocked. No runtime SDK bridge is justified by the observed gaps.

## What the evidence supports

| Boundary | Evidence and conclusion |
| --- | --- |
| R01 inspection | [Rust and SDK comparison](r01-readonly-evidence.md) matched identity, 40 load fields and nine base prediction fields. Sequential reads cannot establish exclusive ownership. |
| R02 lifecycle | [Controlled two-profile run](r02-sdk-live-evidence.md) loaded, inspected and unloaded Architect and Developer under operator exclusivity. Both exact profiles matched. Each unload was followed by an empty check. The 55.941 s total includes setup and observations. It gives no individual switch latency. |
| R03 inference | [Five-request v3](r03-v3-live-evidence.md) passed four scenarios. All four proxied entities matched their corresponding upstream bytes. The final answer failed the literal requirement. A [separate two-request run](r03-followup-live-evidence.md) passed the revised instruction and observed-ID mapping. No real tool executed. |
| M1 batch v2 | [Live evidence](m1-live-evidence.md) confirms exact profile parity on three loads, seven accepted responses with byte equality, queued cancellation and an active disconnect that stayed blocked. The scripted sequence does not qualify P01. |
| Recovery | The [inspected interface](idle-identity-evidence.md) supplies no demonstrated native exclusive lease, restart epoch, atomic exact-instance unload or HTTP-to-prediction completion link. Keep the permit on uncertainty. A later idle observation cannot authorize cleanup. |

## Compatibility and maintenance

The historical [discovery baseline](phase0-discovery.md) recorded LM Studio 0.4.29+2. Some later runs did not recheck app or engine versions. On 2026-12-12 the executable at the running desktop process path reported product 0.4.31.0, file 0.4.31+1. The approved run confirmed the exercised operations on that setup. The file version identifies the desktop executable on disk. Engine version and other combinations remain unverified.

The private native protocol is version-sensitive. Keep the adapter limited to the authenticated numeric-loopback WebSocket session, correlated read RPCs, explicit load channel, inspection and identifier-based unload. Reject unsupported messages, missing close, drift or lost continuity. Recheck pinned declarations and profile goldens on upgrades. Require a fresh approved parity run before extending the supported baseline. Continue to use HTTP/1 for inference. No REST-only lifecycle fallback has demonstrated all critical fields.

The current public SDK source comparison is a development check. The executable launches the installed Node observer for controlled parity tests only. A client built against the same SDK has no demonstrated extra authority for exclusive use, unload or cancellation. Keep protocol assumptions inside the backend plugin and gate unsupported capabilities explicitly.

## Local artifact inventory

The following SHA-256 values were measured on disk. They identify these artifacts only. Source line endings and embedded observation sources affect the build.

| Artifact | SHA-256 |
| --- | --- |
| LM Studio desktop 0.4.31+1 | `44d05f6a256bf66220a4595e68055c0fb1eb8731955f2478fbc1d15027d137d5` |
| Node 26.13.0 | `14319838b3f355e0398c13569a90270bce4fc68f25189f58c59b03dadae0e6d5` |
| SDK 2.1.0 index.mjs | `d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66` |
| SDK index.d.ts | `f226280cbcd0d84af94f273378614988d35d932810d5cc34e35d3be5e43cf128` |
| Lifecycle Cargo.lock | `e1f1ab27c2d47c9f1d2b47a9ca2da62e114aaec64761e701c3cbf32139f0e914` |
| Transport Cargo.lock | `ecdf6c79ee070c1078b49c10d81c240933e68fea2f9645b178372f5d8642d51c` |
| Release qualification-batch.exe | `1e58132c1a766c2b921023a3e8847b0985f4f7bce87fbae806010db5f08aebb8` |

Built offline with Cargo and rustc 1.95.0 on Windows x86_64-pc-windows-msvc. The optimized qualification executable measured **2,647,040 bytes** including embedded review sources. Direct PE imports include Windows kernel, socket, synchronization and entropy libraries, VCRUNTIME140 and Universal CRT API sets. The harness also requires the local reference files, sources and external observer for live use. A clean installation and production footprint remain untested.

```powershell
cargo build --release --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/m1-release/target --bin qualification-batch
cargo metadata --format-version 1 --locked --offline --filter-platform x86_64-pc-windows-msvc --manifest-path spikes/lmstudio-readonly/Cargo.toml
Get-FileHash -Algorithm SHA256 local/m1-release/target/release/qualification-batch.exe
objdump -p local/m1-release/target/release/qualification-batch.exe | Select-String 'DLL Name'
```

The filtered Cargo graph lists 47 third-party packages. Metadata declares 34 with MIT or Apache-2.0 alternatives, 11 MIT, one Unlicense or MIT and one with an additional Unicode-3.0 condition. Both unpublished local packages lack a license field. The installed SDK package declares MIT while its LICENSE file contains Apache-2.0, SHA-256 `3ddf9be5c28fe27dad143a5dc76eea25222ad1dd68934a047064e56ed2fa40c5`. These observations confirm the [provenance discrepancy](protocol-notes.md). Resolve redistribution and notice requirements before packaging. No SDK implementation is bundled here.

## Measurements and independent acceptance

The [offline benchmark](m1-offline-overhead.md) paired 500 fresh direct and proxied loopback requests after warm-up. In the final build the median extra time was 576.3 µs and p95 was 928.9 µs. Earlier p95 values varied widely. The combined client, server and transport example had a sampled peak working set of 6,258,688 bytes. It used synthetic idle verification and no event sink. No performance threshold, model latency or standalone supervisor memory can be inferred.

Formatting, locked offline check, Clippy with warnings denied, 72 lifecycle tests, 17 default and 24 experimental transport tests passed. The two transport modes overlap. Three source-only Node checks passed. The opt-in export ran separately with a fresh ignored directory. The [independent checker](../spikes/lmstudio-readonly/tools/verify_batch.py) reads bounded files and reconstructs the event order, SDK parity, counts and timing samples without calling Rust or a backend.

| Mock outcome | Local / upstream | Loads / verified unloads | Accepted interpretation |
| --- | --- | --- | --- |
| Full disconnect | 9 / 8 | 3 / 2 | Seven complete responses, one interrupted, one abandoned waiter. One startup, two transitions, zero reloads. Efficiency PASS, R03 PARTIAL. |
| Bad tool result | 4 / 4 | 2 / 1 | BLOCKED before follow-up. No complete-window verdict. |
| Final inspection unavailable | 9 / 8 | 3 / 2 | Residency unknown. No idle claim. Efficiency PARTIAL. |
| Clean EOF race | 9 / 8 | 3 / 2 | Eight completions. Active disconnect NOT_EXERCISED. Efficiency PARTIAL. |

The checker rejected each of 84 individual omissions and 84 duplicates from the complete mock trace, contradictory counts, changed identity or configuration, invalid event timing and false cleanup authority. Its output contains only aggregate predicates, counts and durations. Actual journal records stay private. The release plan was checked against 16 source and lockfile bindings, both references and the observer. Synthetic requests, profile settings, deadlines and ceilings were compared to v1. Offline preparation generated no consent.

## Live conclusion and remaining qualification

The [single approved live window](m1-live-evidence.md) took 102.089 s. Measured load and unload intervals occupied 86.916 s of this short workload. The measured schedule met the target of two transitions with zero same-profile reloads. The terminal HTTP block worked. The final observation confirmed Architect residency without establishing idle. No cleanup was attempted.

Proceed to M2 offline. Keep engine cancellation, ownership across restarts and identifier-only unload races open. Current hardware effects, request-driven scheduling, real agent tools, service ownership, recovery, installer, tray and repository pilot remain outside this verdict.

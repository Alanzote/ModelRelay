# Bounded R03 live evidence

**R03 BLOCKED after four requests; partial inference evidence only.** One approved harness attempt on baseline `c735ba10341b37b29f2a63345dc64af7df66abec` ended with native exit 2 and `blocked_uncertain`. No retry, followup, unload or forced cleanup was performed. A separately authorized single read-only postfailure inspection used a fresh SDK guest connection; no inference or mutation followed. The external backend was left running. The exact run-created resident remained at that inspection. A later separately authorized cleanup unloaded it once and verified empty residency; see [cleanup evidence](r03-cleanup-evidence.md). The journal is not continuing ownership authority.

## Directly measured

The bounded official SDK list-only preflight reported zero residents at `2026-12-10T23:50:33.274Z`; its process ran from `23:50:33.0679591Z` to `23:50:33.3030598Z`, duration 232 ms, native exit 0 and empty stderr. It used quiet fresh guest credentials and a cleared environment containing only OS-reported SystemRoot. A listener snapshot found no port 1237 listener; the harness also exclusively bound that port before backend work and independently required empty residency.

The sole actual harness process ran from `2026-12-10T23:50:58.1908752Z` to `23:51:25.9632017Z`, duration **27,772 ms**, native exit **2**. Stdout was empty; stderr contained only the fixed sanitized blocked/recovery message. No application configuration, saved defaults, backend service or downloaded model files were changed.

One Developer startup load reached clean close and exact native verification before inference. An independent offline parser compared the manifest, native capture and separately saved SDK capture: all 40 load fields matched, including context 65536 and eight threads; all nine base prediction fields matched; the type/model/identifier/reference/device identity fields were stable. The SDK before/after model info matched. SDK omits the native engine field; whole native/SDK info-object equality is not claimed. These checks establish configuration parity, not effective hardware behavior.

| Scenario | HTTP | Entity bytes | Harness shape | Same-exchange proxy entity equality | Outcome |
| --- | ---: | ---: | --- | --- | --- |
| Direct baseline | 200 | 1273 | false | Independent generation; not compared | Partial |
| Proxy nonstream | 200 | 789 | false | true | PARTIAL |
| Proxy SSE | 200 | 9342 | true | true | PASS |
| Fixed fixture tool request | 400 | 93 | false | true | PARTIAL; blocked attempt |
| Fixed fixture followup | — | — | — | — | NOT RUN |

SSE shape true proves the implemented checks observed nonempty reasoning, completion usage within 256, stop finish and DONE. It does not independently establish final content correctness. The two nonstream shape failures are composite predicate failures; the retained journal does not identify which predicate failed. Tool fixture mapping was false. The HTTP 400 response body was transient and discarded; its exact explanation is unknown. No model-selected tool or command executed. Independent direct/proxy generations have no byte-equality claim.

The 14 journal records contain four inference intents and four scenario verdicts, no inference summary, no unload intent, no verified-empty cleanup and no completed event. Each recorded proxied verdict follows consuming same-owned full40/idle queued-zero verification in the reviewed source; the direct verdict follows the same check. Individual idle snapshots are not separately journaled. The HTTP 400 then rejected the owned callback and deliberately prevented cleanup. No final empty claim is made. A separately authorized read-only recovery snapshot ran from `2026-12-10T23:53:08.2792812Z` to `23:53:08.4382848Z`, duration 146 ms, exit 0 and empty stderr. It found exactly one resident matching the journal identity and complete 40-field profile, with processing status idle and queued 0. It used only listLoaded and that exact returned SDK handle for info/config/processing reads; no adoption, unload, getOrLoad or inference occurred. Safe evidence is `local/r03-recovery-safe.json`, raw metadata only in ignored `local/r03-recovery-private.json`. This is a snapshot after continuity loss, not a lease or renewed ownership authority.

Private ignored evidence: `local/r03-executor/dcf4c75a-bda0-42e0-9564-6749202dbc1e/journal.jsonl`, with `sdk-preflight.json` and `sdk-developer.json`. The journal contains safe counts/status/booleans and local identity/configuration metadata, not inference prompts/responses/tool arguments. Its approved-run record includes the existing load template configuration. The local manifest and consent contain the fixed reviewed synthetic requests; no generated inference body was persisted. No token was printed or journaled. `local/r03-independent-summary.json` contains the independent safe aggregate.

## Preflight and provenance

Rust and Cargo were 1.95.0, installed Node v26.13.0, installed SDK 2.1.0. LM Studio version and engine version were not freshly queried in this attempt. The tracked tree was clean at the approved baseline before execution; no source, protocol, request or acceptance predicate was changed.

The existing manifest had expired. Pure `plan` generated a fresh UUID and 1800-second expiry; semantic comparison established that only UUID, corresponding temporary identifier and expiry changed. A new separate exact-manifest local consent assertion included experimental operator idle policy. No R02 receipt was reused.

Offline locked `cargo build --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target --bin r03-harness` passed with native exit 0. The pinned SDK declarations, profile provenance and R01 comparator JavaScript checks passed. The first two optional checks initially lacked their required SDK path argument and failed locally before backend contact; the invocation was corrected after reporting the cause. Full 52/18 suites were not repeated because source was unchanged. Build stderr was captured separately as routine native output.

| Rechecked artifact | SHA-256 |
| --- | --- |
| Node executable | `14319838b3f355e0398c13569a90270bce4fc68f25189f58c59b03dadae0e6d5` |
| Installed SDK index | `d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66` |
| Lifecycle Cargo.lock | `e1f1ab27c2d47c9f1d2b47a9ca2da62e114aaec64761e701c3cbf32139f0e914` |
| R03 harness source | `73d1f88f392320419bd0ab4cfc66b0779c63ee5357a3d81270f63932a0c147d4` |
| Lifecycle source | `003c06b5e959f65a106a4abaef084ff941f156d30628f245baf234219fd14ddf` |
| Observer Rust source | `86bcdd9fb5eb3bc7356b3ea5c349141bca31e7bf4588b8b61950949800cd1fbd` |
| Observer JavaScript | `10dab4ffbd83f67ce6ea720006d7e6ee2409923636cde685dc38dc886234559e` |

The installed hashes, observer script bytes and Developer reference source were checked against the reviewed manifest. Profile provenance additionally checked both reference files and independent native goldens. Sanitized executable forms were `r03-harness plan <fresh UUID> <approved existing model> <expiry> <explicit installed Node> <explicit installed SDK> <reviewed hashes>` and exactly once `r03-harness execute local/r03-manifest.json local/r03-operator-consent.json <local token>`. Processes used direct ProcessStartInfo without a shell, hidden windows, redirected streams and native exit capture.

## Limits and recovery

Operator exclusive use and identifier-only unload TOCTOU were explicitly accepted controlled assumptions. Idle is a snapshot, and the binding nonce is not a backend generation. Preexisting external residents were not adopted or unloaded. No retry was used to obtain passing output; no prompts, caps, protocol or tool schema were adjusted.

Original harness normal verified-idle unload and final-empty verification are **NOT RUN**. A later separately authorized recovery performed fresh exact-resident/full40/idle-zero checks, unloaded once and verified empty residency; see [cleanup evidence](r03-cleanup-evidence.md). This did not reuse the journal as unload authorization. Performance beyond total process time, actual hardware effectiveness, cancellation, profile transitions, other platforms, application integration, tray, production readiness are **NOT RUN**. Event-level timing was not measured.

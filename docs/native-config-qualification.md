# Native load configuration qualification - 2026-12-10

**PASS for bounded offline classification and explicit expectation construction.** The additional native load field is `llm.load.llama.cpuThreadPoolSize`, numeric integer `8`. It is a hardware-related load setting, separate from native resident metadata `engine`. Live load parity, engine-effective threads, prediction behavior, idle/generation/exclusivity authorities, R02/R03 and production acceptance remain **NOT RUN**.

## Provenance and set difference

Read-only installed source: `<prototype-dir>\node_modules\@lmstudio\sdk\dist\index.mjs`, SDK **2.1.0**, SHA-256 `d44c6732b8d7abe4061cf42887dd95c537e2b85ad8000b83d25e7ed706a37b66` (rehash matched). References and complete SDK-generated golden maps retain their byte hashes recorded in [offline lifecycle evidence](offline-lifecycle-evidence.md); the offline provenance script rechecked both roles and installed SDK. Saved-default reference SHA-256 remains `929c7df681a24af814662924aadaf9112b54dd984c657a701923a555e26ab928`.

Existing ignored `official-before.json`, `rust-readonly.json` and `official-readonly.json` in `local/protocol-spike/` were inspected locally without new backend requests. Their load-map canonical SHA-256 is recorded in [R01 evidence](r01-readonly-evidence.md): `553194433e0efbf661e465a27d89934d2bf08f37a91f1b68b3dd9874cddb9245`. No raw snapshot is reproduced here or committed.

For **each of the three existing snapshots**, against **each complete 39-field golden**:

- Actual minus intended keys: exactly `{llm.load.llama.cpuThreadPoolSize}`.
- Intended minus actual keys: empty.
- Architect common-key value differences: empty.
- Developer common-key value differences: exactly `{llm.load.contextLength, llm.load.numCpuExpertLayersRatio}`.

Thus the captured map is conditionally equal to the full Architect reference plus explicit eight-thread supplement; it is not equal to the Developer reference plus supplement. This is configuration comparison only: it does not claim the probe loaded either profile, establish model/profile identity authorization, or adopt that preexisting resident. Stable read-only identities and sequential non-atomic observations have the limits recorded in R01. Native resident `engine` exists outside these KV maps; SDK strips that resident member, and it has no role in this set difference.

## Source meaning and intended value

Installed SDK one-based source locations:

| Location | Evidence |
|---|---|
| 444-505 | Public `llmLoadModelConfigSchema`; no public load CPU-thread property |
| 4399-4472 | Public load converter; no mapping for load CPU threads, hence complete 31-field inputs produce 39 native fields without this setting |
| 3739, 3816-3819 | `llm.load` then `llama` scope; `cpuThreadPoolSize`: numeric, minimum 1, machine-dependent, schema default 4 (no `int` flag on this LLM load declaration) |
| 3964-3967 | Load schematics scope under `llm.load`, with llama scope giving exact full key `llm.load.llama.cpuThreadPoolSize` |
| 3889-3902 | Separate `decision.load.llama.cpuThreadPoolSize` declaration includes `int: true`; it is not the LLM load key |
| 1133, 3726, 4638-4640, 4705 | Separate public prediction `cpuThreads`, mapping to `llm.prediction.llama.cpuThreads`; not a load alias |
| 2763-2772, 14146-14184 | Native KV stack / load channel accepts native configuration; source-inferred transport shape only |

The schema describes a CPU thread-pool size, not a measured effective engine thread count. The typed supplement selects the exact integer 8, a supported numeric value; it does not generalize the main LLM schema into a claim that the SDK enforces integral pool sizes. Its default is **4**, so the observed **8** is not justified by a supposed SDK default. `reference/lmstudio/qwen4-q6.saved-defaults.json:47` explicitly records the load key with value **8**; [LM Studio requirements](lmstudio-rust.md) record that saved-default fact, and [R02/R03 plan](r02-r03-test-plan.md) explicitly requires inspection of **eight CPU threads**. That documented eight-thread qualification requirement is the intended value authority; the R01 observation merely corroborates it. Saved defaults are historical reference data and do not prove future inheritance or honoring. Neither load reference contains this public option. No saved/default/live configuration was changed.

## Explicit adapter policy

`profile::LoadSupplement::EightCpuThreads` is a narrow typed opt-in. `ValidatedProfile::with_supplement` first validates the complete unchanged public profile, then binds the one exact native key/value to its full map. `from_profile` and `convert` still produce the original 39-field SDK-equivalent map; neither silently inserts a CPU default. Both immutable 31-field reference files and both golden maps remain byte-exact.

The qualified full 40-field map is used equally in outbound offline load drafts and post-load verification/receipt identity. This requests the setting rather than merely accepting an observed extra. Native-schema representability is established from installed source; backend acceptance and engine honoring are untested. The pure converter and exact comparator reject malformed/duplicate input, require all intended fields, and reject missing/mismatched/unknown additional native fields. No global extra-field allowance or ignored hardware key was introduced. Protocol names remain confined to the existing LM Studio spike adapter, outside generic core/contracts.

Pure ownership and authenticated mock lifecycle tests now select the supplement explicitly. Existing unknown-additional-field blockers remain. Tests for both Architect and Developer prove all 39 original field values are preserved, qualified count is 40, missing supplement/base field fails, wrong thread value/types fail, duplicate thread key fails and an unrelated additional field fails. Base SDK equivalence remains independently tested against complete goldens. This mock policy does not qualify any future backend version or authorize live loading.

## Offline verification

All final commands exited 0 from repository root:

```powershell
cargo fmt --manifest-path spikes/lmstudio-readonly/Cargo.toml -- --check
cargo check --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
cargo clippy --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target --all-targets -- -D warnings
cargo test --offline --locked --manifest-path spikes/lmstudio-readonly/Cargo.toml --target-dir local/protocol-spike/target
node spikes/lmstudio-readonly/tools/test-compare-r01.mjs
node spikes/lmstudio-readonly/tools/test-profile-provenance.mjs <prototype-dir>/node_modules/@lmstudio/sdk/dist/index.mjs
```

**33 Rust tests passed** (12 library, 13 offline lifecycle, eight protocol); binary/doc suites contain zero tests. Both JavaScript checks passed. Initial test run failed in all five lifecycle mock tests because their expected field-count assertion still said 39; corrected that assertion to 40 for the explicitly qualified mocks, with full-map equality and unknown-extra rejection retained. Final checks all passed. Dependencies/manifests/lockfile unchanged. Original prototype and historical spike were read-only; SDK implementation was not copied/executed. No network, model/service/process mutation, inference, app configuration change or new raw backend capture occurred.

Earlier evidence reports describe their historical 39-field slice accurately; their statements that the 40th field remained unclassified are superseded only by this bounded qualification. Supported idle/generation/exclusivity, cancellation completion, identifier-unload TOCTOU, future effective prediction settings and live 40-field load parity remain unresolved. No live harness was added.

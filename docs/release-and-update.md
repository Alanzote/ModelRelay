# Release Packaging (`W02`), CI & GitHub Auto-Update Design

> **Status: Implemented & Signed Off for `v0.1.0` (`W02`, 2026-12-29).** Implements **Path A** (full built-in consent-gated self-updater + cross-platform `tools/package_release.py` + GitHub Actions `ci.yml` & `release.yml` + compiled `PROD_KEYRING` `release-2026-01`) aligned with `MIT OR Apache-2.0`, `rust-version = "1.89"`, Python 3.9+ `tools/test.py` & `tools/version.py`, pure-Rust SHA-256 + `modelrelay-core::platform`, Authenticode desktop verification, structured `DoctorReport`, and OpenCode `v2.7.0`.

This document specifies ModelRelay's reproducible GitHub Release packaging (`W02`), CI verification, and consent-gated self-update architecture across `modelrelay-core`, `modelrelay-ops`, `modelrelay-cli`, `modelrelay-tray` / `modelrelay-ui`, and GitHub Actions.

> **Governance alignment ([AGENTS.md](../AGENTS.md)):** No hidden auto-update, no admin elevation, no telemetry, no unsolicited network calls by default, and no mutation of live provider configs or project skills during binary updates. All transitions use versioned sources, plan/diff preview, explicit consent, ownership receipts, SHA-256 verification, backups, conflict detection, and 1-step rollback.

---

## 1. Design Summary & Locked Choices

| Dimension | Locked Decision |
| --- | --- |
| **Trigger & consent** | Manual check only by default (`modelrelay update check` / Tray *Check for Updates*). Opt-in periodic check-and-notify (`auto_check: true`, default `24h`). Download and apply **always** require explicit user consent. |
| **Release unit** | Coordinated bundle per GitHub Release (`vX.Y.Z` / `vX.Y.Z-rc.N`): one portable `.zip` per target containing core binaries (`modelrelay.exe`, `modelrelay-tray.exe`) + matched first-party plugins (`lmstudio`, `opencode`, `t3-code`), while keeping each plugin's independent SemVer metadata intact. |
| **Install layout** | Portable, user-writable directory (matching `local/operator/`), zero registry installer or admin elevation, atomic staged replacement + timestamped backup receipt for 1-step rollback. |
| **Channels** | `stable` by default; opt-in `prerelease` channel toggle in `config/pins.json`. |
| **Cryptographic trust** | Ed25519-signed `release-manifest.json` (`release-manifest.json.sig`) verified against a compiled-in `key_id` keyring + per-archive and per-file SHA-256 verification. Private key held in a protected GitHub Actions Environment (`release`, required reviewer approval). |
| **Discovery & rate limits** | Public repo `Alanzote/ModelRelay` (zero token required). `stable` fetches `/releases/latest/download/release-manifest.json` (+ `.sig`, zero API rate limit); `prerelease` queries GitHub Releases API with `ETag` (`If-None-Match`) caching. |
| **Rust dependencies** | Cross-platform crates added cleanly to workspace `Cargo.lock` (`ureq` + `rustls`, `zip`, `ed25519-dalek`) confined behind `modelrelay-ops::update` traits so `modelrelay-cli` stays zero-GUI and macOS/Linux share the same engine. |
| **Pin & drift safety** | Update only tracked first-party binaries and plugins; refuse on local binary drift unless explicitly overridden (`--force-drift`); atomically reconcile `plugins/pins.json` -> `config/relay.json` (`backends[].sha256`) -> `config/pins.json` (`relay_sha256`); preserve third-party plugins and user profiles/routes untouched. |
| **Workload & swap safety** | Fail closed on active MCP batches (`BatchGuard`) and in-flight relay inference; cleanly stop idle relay (leaving external backend running); run detached staged helper `modelrelay.exe __apply-update` with crash-safe `update-state/pending.json` journal, rename-aside tolerance for lingering idle `modelrelay.exe mcp` handles (deferred cleanup), and automatic relay/tray relaunch. |
| **Downstream integrations** | Never auto-mutate `opencode.json` or project `SKILL.md` files. Run a read-only check after update and show an actionable banner/summary pointing to existing `skills update` / `provider update` flows. |
| **Pipeline & `W02` closure** | Tag push (`vX.Y.Z` / `vX.Y.Z-rc.N`) builds, verifies, signs, packages clean-machine `.zip` (with `plugins/pins.json` + initial `update-state/receipt.json`), runs a clean-directory unpack smoke test, and publishes a **Draft GitHub Release** for human review & Publish after local desktop/OpenCode sign-off. |

---

## 2. Policy Configuration (`config/pins.json`)

Opt-in update policy lives in `config/pins.json` alongside existing security/network opt-ins (`allow_remote_backend`, `cancel_mode`, `desktop`), keeping `config/relay.json` and `relay_sha256` unchanged:

```json
{
  "relay_sha256": "<64-hex>",
  "cancel_mode": "drain",
  "update": {
    "channel": "stable",
    "auto_check": false,
    "check_interval_hours": 24
  }
}
```

- `update` is optional (`#[serde(default, skip_serializing_if = "Option::is_none")]`) on both `modelrelay_ops::config_mgr::PinsConfigDoc` and `modelrelay_core::live::Pins` (`#[serde(deny_unknown_fields)]` preserved).
- Omitted `update` defaults strictly to `{ channel: "stable", auto_check: false, check_interval_hours: 24 }` — guaranteeing zero background network activity on fresh or upgraded installs.
- `check_interval_hours` is validated to `6..=168` (6 hours to 7 days).

---

## 3. Release Assets, Portable Layout (`W02`) & Manifest Schema

### 3.1 GitHub Release Assets

Every GitHub Release on `Alanzote/ModelRelay` attaches four artifacts:

1. `modelrelay-v<version>-windows-x86_64.zip` — ready-to-run clean-machine portable archive.
2. `release-manifest.json` — canonical UTF-8 JSON (`schema: 1`) describing version, compatibility, changelog highlights, archive digest, and every bundled binary/plugin file.
3. `release-manifest.json.sig` — Ed25519 signature envelope over the exact raw bytes of `release-manifest.json`.
4. `SHA256SUMS` — standard SHA-256 listing of the archive and manifest for manual verification.

### 3.2 Clean-Machine Portable `.zip` Layout (`W02`)

```text
modelrelay-v0.1.0-windows-x86_64.zip
├── modelrelay.exe
├── modelrelay-tray.exe
├── LICENSE-MIT                     # Dual-license text (required for binary redistribution)
├── LICENSE-APACHE                  # Apache-2.0 license text
├── NOTICE                          # Third-party crate & embedded font notices
├── README-FIRST.txt                # Clean-machine quickstart + supported versions pointer
├── plugins/
│   ├── pins.json                   # Pre-generated SHA-256 pins for bundled first-party plugins
│   ├── lmstudio/
│   │   ├── plugin.json
│   │   ├── lmstudio-backend.exe
│   │   ├── lmstudio-observer.exe
│   │   └── observer.json
│   ├── opencode/
│   │   ├── plugin.json
│   │   └── opencode-provider.exe
│   └── t3-code/
│       ├── plugin.json
│       └── t3-code.exe
└── update-state/
    └── receipt.json                # Initial ownership receipt for clean-machine installs
```

- **Zero machine-specific config in `.zip`:** Neither `config/relay.json` nor `config/pins.json` is shipped in the archive. Unzipping on a clean Windows machine and launching `modelrelay-tray.exe` immediately opens the 4-step **Initial Setup** wizard with all bundled first-party plugins pre-pinned and SHA-256 verified.
- **No blind overwrite on update:** During an in-place self-update, the updater **never** overwrites an existing install's `plugins/pins.json` or `update-state/receipt.json` with the archive's template files; it reads only the tracked binary/plugin files and reconciles existing pins transactionally (Section 5).
- **Third-party plugin safety:** Any unknown plugin placed in `plugins/` remains inert and unpinned until explicitly approved via `modelrelay plugins approve` or Settings → *Plugins & Pins*.

### 3.3 `release-manifest.json` (`schema: 1`)

```json
{
  "schema": 1,
  "version": "0.2.0",
  "tag": "v0.2.0",
  "channel": "stable",
  "published_at": "2026-12-29T12:00:00Z",
  "release_url": "https://github.com/Alanzote/ModelRelay/releases/tag/v0.2.0",
  "release_notes": "### Added\n- ...",
  "compat": {
    "min_updater_version": "0.1.0",
    "config_schema": 1,
    "plugin_host_protocol": 1
  },
  "targets": {
    "windows-x86_64": {
      "archive_name": "modelrelay-v0.2.0-windows-x86_64.zip",
      "archive_url": "https://github.com/Alanzote/ModelRelay/releases/download/v0.2.0/modelrelay-v0.2.0-windows-x86_64.zip",
      "archive_size": 18432000,
      "archive_sha256": "<64-hex>",
      "core_files": [
        { "path": "modelrelay.exe", "sha256": "<64-hex>", "size": 5200000 },
        { "path": "modelrelay-tray.exe", "sha256": "<64-hex>", "size": 8400000 }
      ],
      "plugins": [
        {
          "id": "lmstudio",
          "kind": "backend",
          "version": "0.1.0",
          "manifest_path": "plugins/lmstudio/plugin.json",
          "manifest_sha256": "<64-hex>",
          "executable_path": "plugins/lmstudio/lmstudio-backend.exe",
          "executable_sha256": "<64-hex>",
          "files": [
            { "path": "plugins/lmstudio/plugin.json", "sha256": "<64-hex>", "size": 1200 },
            { "path": "plugins/lmstudio/lmstudio-backend.exe", "sha256": "<64-hex>", "size": 2400000 },
            { "path": "plugins/lmstudio/lmstudio-observer.exe", "sha256": "<64-hex>", "size": 1900000 },
            { "path": "plugins/lmstudio/observer.json", "sha256": "<64-hex>", "size": 900 }
          ]
        }
      ]
    }
  }
}
```

### 3.4 `release-manifest.json.sig` (`schema: 1`)

```json
{
  "schema": 1,
  "algorithm": "ed25519",
  "key_id": "release-2026-01",
  "manifest_sha256": "<64-hex>",
  "signature_b64": "<base64-64-byte-ed25519-signature>"
}
```

---

## 4. Cryptographic Verification, Discovery & Security Boundaries

### 4.1 Ed25519 Keyring & Key Rotation
- `modelrelay-ops::update::trust` compiles in a static keyring slice: `[(key_id, [u8; 32])]`.
- Verification steps (all fail-closed):
  1. Download `release-manifest.json` (hard cap: `512 KiB`) and `release-manifest.json.sig` (hard cap: `4 KiB`).
  2. Parse signature JSON (`schema == 1`, `algorithm == "ed25519"`), look up `key_id` in the compiled keyring.
  3. Verify `sha256(raw_manifest_bytes) == sig.manifest_sha256` and `ed25519_verify(pubkey, raw_manifest_bytes, signature)`.
  4. Parse `release-manifest.json` (`schema == 1`), validate SemVer `version`, validate `archive_url` strictly uses `https://` on allowlisted GitHub release hosts (`github.com`, `objects.githubusercontent.com`, `release-assets.githubusercontent.com`), validate every relative `path` (no `..`, no drive letters, no absolute paths, no symlinks/reparse points), and verify `archive_size <= 256 MiB`.
- **Key rotation procedure:** Add new `key_id` + public key to the compiled keyring in release `N`, switch the `release` GitHub Environment secret to the new key in release `N+1`, and retire the old public key only after `min_updater_version >= N`.
- **Offline test isolation:** Release builds (`#[cfg(not(debug_assertions))]`) strictly enforce the compiled-in keyring and GitHub HTTPS hosts with zero environment-variable trust overrides. Debug/test builds (and unit tests using injected transport/keyring traits) accept loopback test endpoints and synthetic Ed25519 keys so `tests/offline/update_cli.py` verifies the full download/verify/swap/rollback path deterministically offline.

### 4.2 GitHub Discovery Without Tokens or Rate-Limit Failures
- **Stable channel:**
  - `GET https://github.com/Alanzote/ModelRelay/releases/latest/download/release-manifest.json`
  - `GET https://github.com/Alanzote/ModelRelay/releases/latest/download/release-manifest.json.sig`
  - Follows GitHub's `302` redirect to CDN assets directly — zero `api.github.com` 60 req/hr IP quota usage.
- **Pre-release channel:**
  - `GET https://api.github.com/repos/Alanzote/ModelRelay/releases?per_page=10` with `Accept: application/vnd.github+json`, static `User-Agent: ModelRelay/<version>`, and `If-None-Match: <cached_etag>`.
  - `304 Not Modified` consumes zero API quota and reuses the cached verified metadata.
  - Ignores `draft == true` releases, selects the highest SemVer tag (comparing stable and prerelease releases under SemVer 2.0.0 precedence), and fetches its signed `release-manifest.json` + `.sig`.
- **Network hygiene:** Bounded connect (`10 s`), metadata (`20 s`), and archive (`300 s`) timeouts; strictly `https://` in release builds; zero retry storms on periodic checks (on transient network failure, record timestamp + content-free error code in `update-state/cache.json` and wait until the next interval or manual check).

---

## 5. Compatibility, Drift Detection, Adoption & Pin Reconciliation

### 5.1 Version & Compatibility Rules
- **SemVer comparison:** Compare target `manifest.version` against current `CARGO_PKG_VERSION` + build metadata:
  - Target `> current`: eligible upgrade.
  - Target `== current` and current is a dev build (`+g<sha>[.dirty]`): normal `check` reports "up to date (local dev build)"; explicit `plan`/`apply` warns clearly (*"Replacing local dev build `0.1.0+g...` with release `0.1.0`"*) and requires consent.
  - Target `< current`: **blocked fail-closed** (anti-rollback). Overridable only via explicit CLI `--allow-downgrade` (Tray UI never exposes arbitrary downgrade; 1-step local revert uses `Rollback`).
- **Breaking compatibility gates:**
  - If `current_version < manifest.compat.min_updater_version`, fail closed with migration instructions (e.g., manual intermediate upgrade).
  - If `manifest.compat.config_schema != SUPPORTED_CONFIG_SCHEMA` or `plugin_host_protocol != 1`, fail closed before downloading the archive.

### 5.2 First-Time Adoption (`update-state/receipt.json`)
If `<install_dir>/update-state/receipt.json` does not exist (e.g., an existing `local/operator/` deployment or a manually unpacked pre-updater install):
1. Inspect existing binaries (`modelrelay.exe`, `modelrelay-tray.exe`) and `plugins/pins.json`.
2. Intersect pinned plugin IDs in `plugins/pins.json` with first-party plugin IDs advertised by the signed manifest.
3. Flag the plan explicitly as **`First-time adoption`** (showing which existing binaries and plugins will be adopted and backed up).
4. Upon explicit user consent (`APPLY` or Tray confirmation), back up the existing files and write `update-state/receipt.json` as part of the commit.

### 5.3 Local Drift Protection & Atomic 3-Link Pin Reconciliation
- **Scoped updates:** Only core binaries present in the install and first-party plugins tracked in `update-state/receipt.json` (or adopted from `plugins/pins.json`) are updated. Third-party plugins and user-disabled first-party plugins are never added, modified, or removed.
- **Drift check (when receipt exists):** Hash every tracked binary and plugin file on disk and compare against `update-state/receipt.json` (and `plugins/pins.json` for plugins). If any file drifted externally, fail closed with exact path diffs unless `--force-drift` is explicitly passed on CLI.
- **Atomic pin reconciliation inside the update transaction:**
  1. **`plugins/pins.json`:** Update `manifest_sha256` and `executable_sha256` for each updated tracked plugin; preserve all third-party/custom plugin entries verbatim.
  2. **`config/relay.json` (if present):** For every `backends[i]` whose `plugin` ID matches an updated backend plugin, update `backends[i].sha256` to the new `executable_sha256`; preserve models, profiles, routes, roles, endpoints, and settings byte-for-byte in structure.
  3. **`config/pins.json` (if present):** Recompute `relay_sha256 = sha256(updated_relay_json_bytes)`; preserve `desktop` (including `verify: "authenticode"` / `"sha256"`), `allow_remote_backend`, `cancel_mode`, and `update` policy verbatim.

---

## 6. Workload Safety Guards & Crash-Safe Windows Self-Swap

### 6.1 State Directory Layout (`<install_dir>/update-state/`)

```text
update-state/
├── receipt.json          # Owned release version, tracked files & SHA-256s, last tx id
├── pending.json          # Present ONLY during active swap/rollback (crash-recovery lock)
├── cache.json            # Last check UTC ts, ETag, cached verified manifest summary
├── cleanup.json          # Paths of lingering renamed .old binaries awaiting deferred unlink
├── stage-<tx>/           # Verified download & extracted payload (deleted after commit)
└── backups/
    └── tx-<tx>/          # Complete pre-update snapshot + rollback.json manifest
```

### 6.2 Preflight & Transaction Flow

```mermaid
flowchart TD
  P0["Preflight: fs_safe chain + no pending.json + BatchGuard + relay idle + drift check"] --> G1{"Blocked?"}
  G1 -- "Active batch / busy inference / drift / pending lock" --> FAIL["Fail closed (zero mutations)"]
  G1 -- "Clear" --> S1["Download .zip -> stage-<tx>/ -> verify size + archive SHA-256"]
  S1 --> S2["Extract safely (reject zip-slip, symlinks, unexpected paths) -> verify every file SHA-256"]
  S2 --> S3["Compute reconciled plugins/pins.json, config/relay.json, config/pins.json in stage-<tx>/"]
  S3 --> S4{"Relay running & idle?"}
  S4 -- Yes --> S5["Clean stop via control pipe (drain + verify empty; external backend stays running); restart_relay=true"]
  S4 -- No --> S6["restart_relay=false"]
  S5 --> H1["Spawn detached stage-<tx>/new/modelrelay.exe __apply-update --tx <tx> --wait-pid <pid>"]
  S6 --> H1
  H1 --> H2["Caller CLI/Tray exits cleanly -> Helper writes update-state/pending.json"]
  H2 --> H3["Move replaced binaries/plugins/pins -> backups/tx-<tx>/ (rename-aside tolerates lingering idle MCP handles)"]
  H3 --> H4["Move verified new binaries/plugins + reconciled pins into place -> verify final on-disk SHA-256"]
  H4 -- Error --> RB["Auto-restore backups/tx-<tx>/ -> record failure detail"]
  H4 -- OK --> DONE["Write receipt.json -> clear pending.json -> remove stage-<tx>/ -> relaunch relay/tray"]
  DONE --> POST["Read-only check of provider-state/ & skill-state/ -> banner if downstream updates available"]
```

### 6.3 Key Safety Guarantees
- **Active MCP batch protection (`BatchGuard`):** Scans all managed projects via shared `modelrelay_ops::BatchGuard` before stopping the relay or staging live swaps; fails closed on any open or corrupt batch.
- **Idle vs. busy relay protection:** Queries the authenticated named-pipe `control::Status`. If `inflight > 0`, `queued > 0`, or `phase` is loading/unloading/cancelling, fails closed immediately without interrupting inference. If running and idle, performs the exact same verified shutdown as `modelrelay stop` (leaving external backends running and verifying owned desktop/service quiescence).
- **Windows locked-binary handling:**
  - `modelrelay-tray.exe` and the initiating `modelrelay.exe` exit cleanly while the detached staged helper (`CREATE_BREAKAWAY_FROM_JOB | CREATE_NO_WINDOW`) waits on `--wait-pid` (bounded timeout `15 s`).
  - If an idle editor holds an open handle on `modelrelay.exe mcp`, Windows still permits same-volume atomic rename of `modelrelay.exe` into `backups/tx-<tx>/` (or `modelrelay.exe.<tx>.old` if backup move hits a cross-directory handle lock, recording it in `cleanup.json` for deferred deletion on subsequent startups) so the new `modelrelay.exe` lands cleanly without killing editor processes.
  - Because `modelrelay-tray.exe` preserves its executable path across updates, existing `D03` login companion (`autostart-state/receipt.json`) entries remain valid with zero drift.
- **1-step Rollback (`modelrelay update rollback`):**
  - Verifies `backups/tx-<last>/rollback.json` and current receipt parity, runs `BatchGuard` + idle-relay stop, spawns a staged helper copy to restore binaries, plugins, `plugins/pins.json`, `config/relay.json`, and `config/pins.json`, verifies restored SHA-256 digests, updates `receipt.json`, and restarts relay/tray.
- **Downstream read-only post-update check:**
  - Never touches `~/.config/opencode/opencode.json` or any project `SKILL.md` file.
  - Inspects `provider-state/` and `skill-state/` read-only after update/startup and surfaces a concise notice (CLI stdout + Tray Overview banner) when managed OpenCode config or project role skills can be upgraded via `modelrelay provider update` / `modelrelay skills update`.

---

## 7. CLI & Tray UI Surfaces

### 7.1 CLI (`modelrelay update`)
Follows the exact transactional conventions of `modelrelay provider`, `modelrelay skills`, and `modelrelay autostart`:

- `modelrelay update status [--json]` — installed version, build type (release vs dev `+g<sha>`), channel, `auto_check` status, receipt/adoption status, last check time, rollback target, and any `pending.json` crash lock.
- `modelrelay update check [--channel stable|prerelease] [--json]` — fetches & verifies signed manifest, prints current vs available version, component/plugin diffs, and release highlights.
- `modelrelay update plan [--channel ...] [--allow-downgrade] [--force-drift] [--json]` — full dry-run transaction plan: binaries, plugin version & hash diffs, chained pin updates (`plugins/pins.json` / `relay.json` / `config/pins.json`), adoption/dev-build warnings, and `BatchGuard`/relay preflight status.
- `modelrelay update apply [--channel ...] [--allow-downgrade] [--force-drift] [--yes]` — displays full plan/diff, requires typing `APPLY` (unless `--yes`), verifies archive, stops idle relay if needed, launches `__apply-update`, and prints post-update status + any downstream skills/provider advisory.
- `modelrelay update rollback [--yes]` — previews 1-step rollback diff from `backups/tx-<last>/`, requires `APPLY` (unless `--yes`), and restores via staged helper.
- Hidden internal entrypoint: `modelrelay __apply-update --tx <id> --wait-pid <pid> [--relaunch-tray] [--relaunch-relay]` (invoked only from a staged helper with validated `stage-<tx>/plan.json` or `backups/tx-<tx>/rollback.json`).

### 7.2 Tray UI (`modelrelay-ui`)
All network I/O and archive staging run on the background UI worker thread — never blocking the `winit`/`egui` event loop:

- **Settings → Updates** (under *Backend & Desktop* or dedicated Settings section):
  - Current version (`0.1.0`) + release channel (`Stable` / `Pre-release`) + opt-in **Check for updates automatically** toggle + cadence (`24h`), saved cleanly through `config_mgr` (`config/pins.json`).
  - **Check Now** button (live status: checking / up to date / update available / error with content-free reason).
  - **Rollback Last Update** button (enabled only when `backups/tx-<last>/` is present and valid).
- **Tray Popover & Overview:**
  - Subtle non-blocking badge/banner when a verified newer release is available (*"Update available: v0.2.0 — Review"*), clicking opens the Update Modal.
  - Non-blocking post-update advisory banner when downstream OpenCode config or project skills have newer templates available (links directly to *Projects* / *Settings → Integrations*).
- **Update Modal (2-click preview/confirm, viewport-responsive):**
  - Shows version transition (`0.1.0 -> 0.2.0`), per-component/plugin SemVer diff table, `CHANGELOG` release notes + clickable GitHub Release link, chained pin summary, and live `BatchGuard` / relay-state readiness indicator.
  - Disables *Download & Update* with clear explanation whenever an active MCP batch or in-flight inference is detected.
  - Displays real phase progress (*Downloading → Verifying Ed25519 & SHA-256 → Stopping idle relay → Applying & restarting*) and gracefully exits the tray for `__apply-update` handoff.

---

## 8. GitHub Actions CI & Release Pipelines

### 8.1 Continuous Integration (`.github/workflows/ci.yml`)
Triggered on `push` to `main` and `pull_request` to `main`:
- **`windows` (`windows-latest`):** Runs `python -B tools/test.py` (Rust fmt, strict Clippy `-D warnings` with MSRV `1.89`, Rust tests across all 5 manifests, zero-GUI CLI dep check, `python -B tools/version.py check`, `./tests/offline/windows_resources.ps1`, and all offline Python suites including `tests/offline/update_cli.py`).
- **`non-windows-check` (`ubuntu-latest`, `macos-latest`):** Runs `cargo check --locked --workspace --all-targets` and `python3 -B tools/version.py check` to guard the cross-platform `modelrelay-core::platform` and `modelrelay-ops` seams against Windows-only regressions.

### 8.2 Release Pipeline (`.github/workflows/release.yml`)
Triggered on SemVer tag push: `v[0-9]+.[0-9]+.[0-9]+*` (tags containing `-`, such as `v0.2.0-rc.1`, are automatically marked `channel: "prerelease"` and `prerelease: true`).

#### Job 1: `build-and-verify` (`runs-on: windows-latest`)
1. Checkout with full tags (`fetch-depth: 0`).
2. **Version & tag parity:** Verify `GITHUB_REF_NAME == "v<workspace_version>"` and run `python -B tools/version.py check`.
3. **Quality & offline gates:** Run `python -B tools/test.py` (covers `cargo fmt --check`, strict `clippy --locked --all-targets -- -D warnings`, zero-GUI CLI check, all 5 Cargo manifests, `windows_resources.ps1`, and all offline Python suites).
4. **Locked release builds & portable `.zip` packaging (`python -B tools/package_release.py --smoke-test`):**
   - Builds locked release binaries (`modelrelay.exe`, `modelrelay-tray.exe`, `lmstudio-backend.exe`, `lmstudio-observer.exe`, `opencode-provider.exe`, `t3-code.exe`) and runs `./tests/offline/windows_resources.ps1 -Directory target/release`.
   - Extracts the matching version section from `CHANGELOG.md` (fails closed if missing or empty).
   - Assembles the clean-machine directory (`modelrelay.exe`, `modelrelay-tray.exe`, `LICENSE-MIT`, `LICENSE-APACHE`, `NOTICE`, `README-FIRST.txt`, `plugins/<id>/`, pre-generated `plugins/pins.json`, initial `update-state/receipt.json`).
   - Produces `modelrelay-v<ver>-windows-x86_64.zip`, `release-manifest.json`, and `SHA256SUMS`.
   - Runs the **clean-machine unpack smoke test (`W02`)**: unzips into an isolated temp directory outside the repo checkout and verifies `modelrelay.exe --version` (clean `X.Y.Z`, no `+g<sha>`), `modelrelay.exe plugins --json` (`3/3` pinned), `modelrelay.exe update status --json` (valid receipt), bundled `LICENSE-MIT`/`LICENSE-APACHE`/`NOTICE`, and `windows_resources.ps1`.
5. Upload unsigned bundle artifacts to Job 2.

#### Job 2: `sign-and-draft` (`needs: build-and-verify`, `environment: release`)
- Protected by GitHub Environment **required reviewer approval** before accessing the signing secret (`MODELRELAY_RELEASE_SIGNING_KEY`, Ed25519 seed, plus `MODELRELAY_RELEASE_KEY_ID`).
1. Download Job 1 artifacts and recompute `SHA256SUMS` parity.
2. Sign raw `release-manifest.json` bytes with Ed25519 (`cargo run --locked --package modelrelay-ops --example release_sign -- sign`) -> `release-manifest.json.sig`.
3. Verify `release-manifest.json.sig` against the committed public key in the repository (fail closed on mismatch).
4. Create a **Draft GitHub Release** (`draft: true`, `prerelease: <auto>`) with extracted `CHANGELOG.md` notes and all 4 attached assets (`*.zip`, `release-manifest.json`, `release-manifest.json.sig`, `SHA256SUMS`).

---

## 9. Supported Versions & `W02` Release Sign-Off Checklist

### 9.1 Supported Versions Matrix (baseline for `v0.1.0`)

| Component | Supported / Verified Baseline | Notes |
| --- | --- | --- |
| **Operating System** | Windows 10 / Windows 11 (`x86_64`) | User-writable portable folder; zero admin elevation required. Core/CLI/MCP/UI OS seams prepared for Linux/macOS ([docs/porting.md](porting.md)). |
| **Inference Backend** | LM Studio `0.4.31+1` (`llama.cpp 2.90.0` CUDA) via `lmstudio-backend` `0.1.0` | Verified native WS lifecycle, 40/41-field drift checks, `http_cancel` (`wait_idle`), and `raw_engine_benchmark`. |
| **Agentic Platform** | OpenCode `v2.7.0` (`opencode_compat` 3/3 + `opencode_roles` 6/6 verified 2026-12-29) via `opencode-provider` `0.1.0` | Managed `providers.modelrelay`, `mcp.servers.modelrelay`, and `.opencode/skills`. |
| **Skill Platform** | T3 Code via `t3-code` `0.1.0` | Guided manual MCP delivery + role skill bindings (`architect`, `coordinator`, `developer`). |
| **Hardware Monitor** | Optional NVIDIA NVML (`nvml.dll`) + Win32 CPU/RAM | Degrades cleanly on non-NVIDIA / headless systems. |

*(Update this table and `CHANGELOG.md` before cutting each release tag.)*

### 9.2 Pre-Publish `W02` Release Sign-Off Checklist
Before clicking **Publish** on any Draft GitHub Release:
1. Update `CHANGELOG.md` (move `[Unreleased]` into `[X.Y.Z] — YYYY-MM-DD`) and verify `python -B tools/version.py check` is green.
2. Verify all offline suites pass locally (`python -B tools/test.py` or `--offline`).
3. Run the job-free interactive Windows desktop suite locally (`python -B tools/test.py --skip-build --desktop --tray --lifetime`).
4. Run OpenCode compatibility verification (`python -B tools/test.py --skip-build --opencode`, verified on `v2.7.0`).
5. Cut annotated Git tags per [docs/versioning.md](versioning.md#4-git-tags--release-workflow): `vX.Y.Z` (and matching `plugin/<id>/vX.Y.Z` for plugins whose version changed), push tags, approve the `release` GitHub Environment gate.
6. Download the Draft `.zip` into a clean temp folder on Windows, verify `SHA256SUMS`, launch `modelrelay-tray.exe` to confirm clean Initial Setup startup, and test an in-place upgrade + rollback on a disposable copy of `local/operator/`.
7. Click **Publish** on the Draft GitHub Release.

---

## 10. Phased Implementation Plan

| Phase | Scope | Key Acceptance Gates |
| --- | --- | --- |
| **Phase 1: Core Engine, Trust & `DoctorReport` (`modelrelay-ops::update`)** | Add MSRV-verified (`<= 1.89`) cached crates (`ureq`, `rustls`, `rustls-native-certs`, `ring`, `zip`, `ed25519-dalek`, `base64`) to workspace `Cargo.lock` + update `NOTICE`; add `UpdateChannel`/`UpdatePolicy` to `modelrelay-core` & `config_mgr`; implement typed `release-manifest.json`, Ed25519 keyring verification, `stable`/`prerelease` discovery with `ETag` cache, drift/adoption/compatibility checks, 3-link pin reconciliation (preserving `desktop.verify`), and `Updates` check in `DoctorReport`. | Unit tests for Ed25519 valid/tampered/wrong-key/rotation, zip-slip/symlink/size-limit rejection, anti-rollback, dev-build warnings, first-time adoption, and 3-link pin math; zero GUI deps on `modelrelay-cli`; MSRV `1.89` Clippy clean. |
| **Phase 2: Staged Helper & CLI (`modelrelay update` + `__apply-update`)** | Implement `update-state/` (`receipt.json`, `pending.json`, `cleanup.json`, `backups/tx-<tx>/`), `BatchGuard` + idle-relay stop integration, OS-isolated detached `__apply-update` swap + auto-rollback + 1-step `rollback`, downstream read-only drift summary, `examples/release_sign.rs`, and `modelrelay update status\|check\|plan\|apply\|rollback`. | New offline Python suite `tests/offline/update_cli.py` (using `tests/_platform.py`) against loopback HTTP mock release server with synthetic Ed25519 keys: upgrade, locked-file rename-aside, active-batch refusal, busy-relay refusal, drift refusal, tamper refusal, crash-lock detection, `DoctorReport` warning, `ETag` 304 caching, and 1-step rollback. |
| **Phase 3: Tray UI Integration (`modelrelay-ui` + `modelrelay-tray`)** | Add non-blocking background periodic check timer (strictly when `auto_check == true`), *Settings → Backend & Desktop → Updates* card, Popover/Overview update badge, viewport-responsive Update Modal with live phase progress & rollback confirmation, and downstream drift banner. | Headless `egui` render & state-machine tests (`crates/modelrelay-ui/tests/headless_ui.rs`), vendor-neutrality check, and zero blocking on UI event loop. |
| **Phase 4: Cross-Platform Packaging, CI & Release Workflows (`W02`)** | Add `tools/package_release.py` (portable `.zip` + `LICENSE-MIT`/`LICENSE-APACHE`/`NOTICE`/`README-FIRST.txt` + `plugins/pins.json` + initial `update-state/receipt.json` + `CHANGELOG.md` extractor + `release-manifest.json` + `SHA256SUMS` + `--smoke-test`), `.github/workflows/ci.yml`, `.github/workflows/release.yml`, and `SECURITY.md` update. | Local `python -B tools/package_release.py --version 0.1.0 --out-dir local/release-dryrun --offline --smoke-test` + full `python -B tools/test.py --offline` PASS. |
| **Phase 5: `W02` Live Sign-Off & First Release (`v0.1.0`)** | Generate production Ed25519 keypair, configure GitHub `release` Environment + secrets, commit public key in keyring, re-run local `--desktop --tray --lifetime` + `--opencode` + clean-machine `.zip` smoke test, cut `v0.1.0` + `plugin/*/v0.1.0` tags, review & publish Draft release. | Full `W02` checklist recorded in `STATUS.md`. |

---

## 11. Ecosystem & Package Manager Notes (For Revisit)

Before starting Phase 1 later, revisit whether to execute the full self-updater above (**Path A**) or pick a leaner/package-manager variant:

- **Rust updater crates (`self_update`, `cargo-dist` + `axoupdater`, `velopack`):** The generic GitHub HTTP + `.zip` + Ed25519 layer is small (~300 LOC on top of `ureq` + `zip` + `ed25519-dalek`, already cached locally), whereas ~70% of the design is ModelRelay-specific (6-binary / 3-plugin bundle, 3-link SHA-256 pin reconciliation, `BatchGuard`, idle-relay shutdown, and 1-step rollback) that off-the-shelf crates do not handle. `cargo-dist` also clashes with ModelRelay's 5 separate Cargo manifests, and `velopack` takes over install layout and requires `.NET`/`vpk` in CI.
- **Windows package managers (`winget`, `scoop`):** Today ModelRelay resolves `config/`, `plugins/`, `logs/`, and `*-state/` strictly beside `modelrelay.exe` (`current_exe().parent()`) and rejects NTFS junctions/reparse points (`0x400`) in `fs_safe::check_directory_chain` and `live.rs`. As a result, Scoop's junction-based `current\`/`persist\` layout would fail closed as-is, and WinGet's `portable` zip replaces its package directory on upgrade unless mutable user data is moved to `%LOCALAPPDATA%\ModelRelay` (or packaged in a per-user installer). External package managers also cannot check `BatchGuard`, drain an idle relay, or reconcile `config/relay.json` `backends[].sha256` + `config/pins.json` `relay_sha256`.
- **Revisit options:**
  - **Path A (this spec):** Portable directory + full built-in consent-gated self-updater + GitHub Actions Draft release pipeline.
  - **Path B (lean `W02`):** Ship GitHub Actions `.zip` + `SHA256SUMS` + signed manifest, plus only opt-in **Update Check & Notify** and `modelrelay update reconcile-pins` in-app (deferring `__apply-update` binary self-swap).
  - **Path C (package-manager-first):** Separate mutable state into `%LOCALAPPDATA%\ModelRelay` (with opt-in portable mode), ship a per-user installer + `wingetcreate` automation, and keep lightweight check-and-notify + pin reconciliation in-app.

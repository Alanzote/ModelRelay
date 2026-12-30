# ModelRelay Versioning Policy

ModelRelay uses [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html) starting from **`0.1.0`**.

> Historical pre-reset prototypes (`v1`, `v2`, `v3-alpha`, `v3.1`–`v3.4`) are preserved verbatim as dated evidence in [docs/history/](history/README.md).

## 1. SemVer bump rules

- **Pre-1.0 (`0.MINOR.PATCH`):**
  - Bump **`MINOR`** (`0.2.0`) for breaking changes, new public contracts/capabilities, or skill contract changes.
  - Bump **`PATCH`** (`0.1.1`) for backward-compatible bug fixes and internal polish.
- **Post-1.0 (`MAJOR.MINOR.PATCH`):** standard SemVer 2.0.0 (`MAJOR` for breaking public contract changes, `MINOR` for backward-compatible features, `PATCH` for fixes).

## 2. Component coupling

| Component | Versioning | Source of truth |
| --- | --- | --- |
| Workspace crates (`crates/*`) | Lockstep | Root `[workspace.package].version` in `Cargo.toml` (all crates inherit `version.workspace = true`; `crates/modelrelay-plugin-sdk/Cargo.toml` mirrors it explicitly so standalone plugin workspaces can depend on it by path, enforced by `python -B tools/version.py check`). |
| First-party plugins (`plugins/*`, `tests/fixtures/mock-backend`) | Independent SemVer | Each plugin's own `Cargo.toml` `version` and required `"version"` field in `plugin.json` (plus `observer.json` / `fixture.json`), validated by `modelrelay-plugin-sdk::manifest::is_valid_semver`. |
| Wire protocols & JSON schemas | Decoupled integers | `schema: 1`, `host: 1`, `min: 1`, `max: 1`, and `HelloReply.version: 1` evolve independently of product SemVer. |
| Role skills (`SKILL.md` / `READY`) | Clean workspace `X.Y.Z` | Derived from `modelrelay_skills::VERSION` (`CARGO_PKG_VERSION`) and injected into platform plugin fragments via `{{version}}`. Never includes `+g<sha>` build metadata so skill SHA-256 digests stay stable across commits on the same version. |

## 3. Build metadata & surfacing

Untagged builds compute SemVer 2.0.0 build metadata at compile time (`crates/modelrelay-core/build.rs` and `crates/modelrelay-mcp/build.rs`):

- Debug builds (`PROFILE=debug`, unless `MODELRELAY_BUILD_METADATA=git` is set) -> **`X.Y.Z+dev`** (avoids watching `.git/*` so routine commits and staging do not invalidate `modelrelay-core` and balloon `target/debug/`)
- Release build on exact matching Git tag (`vX.Y.Z`) with a clean working tree -> **`X.Y.Z`**
- Untagged release build or dirty tree (or debug with `MODELRELAY_BUILD_METADATA=git`) -> **`X.Y.Z+g<shortsha>`** or **`X.Y.Z+g<shortsha>.dirty`**
- Outside a Git checkout or with `MODELRELAY_BUILD_METADATA=none` -> **`X.Y.Z`**

| Surface | Format |
| --- | --- |
| `modelrelay --version` | `X.Y.Z[+g<sha>[.dirty]]` |
| Tray UI (nav rail footer, popover header) | `X.Y.Z[+g<sha>[.dirty]]` (plus plugin `vX.Y.Z` in Settings -> Plugins & Pins) |
| HTTP `GET /status` & named-pipe `control::Status` | `version` field: `X.Y.Z[+g<sha>[.dirty]]` |
| MCP `initialize.serverInfo.version` | `X.Y.Z[+g<sha>[.dirty]]` |
| Operator JSONL `startup` log & `modelrelay doctor` | Build version + verified plugin version |
| Diagnostics export header (`relay`) | `X.Y.Z[+g<sha>[.dirty]]` |
| Windows PE `FileVersion` / `ProductVersion` | Clean `X.Y.Z` + numeric `X,Y,Z,0` on `modelrelay.exe`, `modelrelay-tray.exe`, and first-party plugin `.exe`s |
| Rendered `SKILL.md` header & MCP `READY` line | Clean `X.Y.Z` (`ModelRelay X.Y.Z` / `READY X.Y.Z ...`) |

## 4. Git tags & release workflow

- **Core tags:** `vX.Y.Z` (e.g. `v0.1.0`)
- **Independent plugin tags:** `plugin/<id>/vX.Y.Z` (e.g. `plugin/lmstudio/v0.1.0`, `plugin/opencode/v0.1.0`, `plugin/t3-code/v0.1.0`)
- Tags are cut only when preparing public/external release packages; user-facing PRs add fragment files under [`docs/changelog.d/`](changelog.d/README.md) (never editing `CHANGELOG.md` directly on feature/fix PRs), while `STATUS.md` records releases, live qualifications, and milestone sign-offs and `DECISIONS.md` records architecture decisions.
- On every release cut, run `python -B tools/version.py changelog <version>` to roll all fragments into `CHANGELOG.md` and delete the consumed files from `docs/changelog.d/` (`tools/package_release.py` fails closed if unconsumed fragments remain).

## 5. Tooling & automated drift checks

```bash
# Inspect current workspace, SDK, and plugin versions
python -B tools/version.py show

# Enforce all workspace, plugin manifest, legacy-identifier, and docs/changelog.d/ invariants (also run by tools/test.py)
python -B tools/version.py check

# Bump workspace or an individual plugin cleanly
python -B tools/version.py set 0.2.0 --target workspace
python -B tools/version.py set 0.2.0 --target lmstudio

# Preview or roll up docs/changelog.d/ fragments into CHANGELOG.md and delete consumed fragments
python -B tools/version.py changelog 0.2.0 --dry-run
python -B tools/version.py changelog 0.2.0

# Verify Windows PE VERSIONINFO & icons across CLI, tray, and first-party plugins (Windows)
./tests/offline/windows_resources.ps1
```

## 6. Legacy `agent-v3` batch store migration

Repositories with historical `agent-v3` batch stores (`schema: "v3-alpha"`) can be migrated non-destructively to the schema-1 `batches` store using `tools/migrate_agent_v3_store.py`:

```powershell
# Preview migration (dry-run by default)
python -B tools/migrate_agent_v3_store.py --project C:\Path\To\Repo

# Apply non-destructively (keeps agent-v3 intact as backup)
python -B tools/migrate_agent_v3_store.py --project C:\Path\To\Repo --apply
```

Project skill receipts (`skill-state/`) upgrade through standard `modelrelay skills update <repo> --binding t3-code`.

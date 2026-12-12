# M2 offline contract · version 1

The M2 commands validate one backend instance with any number of profiles. They start no listener or model lifecycle. The later [M3 simulation](m3-simulation.md) adds a separate command and capability. The [host](../src/lib.rs) and [fixture](../fixtures/mock-backend/src/main.rs) compile in separate Cargo workspaces. The fixture implements the wire format without host imports.

## Try it

Run [the offline checks](../TESTING.md) first. To inspect the example manually, use this PowerShell block at the repository root. It creates a fresh directory and pins only the fixture you just built from reviewed repository source. Never generate consent automatically for an unknown executable.

```powershell
& {
    $ErrorActionPreference = 'Stop'
    $root = "local/demo-$([guid]::NewGuid())"
    $dir = "$root/plugins/fixture"
    New-Item -ItemType Directory -Path $dir | Out-Null
    Copy-Item fixtures/mock-backend/plugin.json $dir
    Copy-Item local/mock-build/debug/mock-backend.exe $dir
    $hash = (Get-FileHash "$dir/mock-backend.exe" -Algorithm SHA256).Hash.ToLowerInvariant()
    $example = Get-Content fixtures/mock-backend/relay.example.json -Raw
    $example.Replace('REPLACE_WITH_REVIEWED_SHA256', $hash) |
        Set-Content "$root/relay.json" -Encoding ascii
    & ./target/debug/modelrelay.exe discover $root
    if ($LASTEXITCODE) { throw 'Discovery failed' }
    & ./target/debug/modelrelay.exe check $root
    if ($LASTEXITCODE) { throw 'Check failed' }
}
```

`discover` lists manifest IDs without execution or consent. `check` starts the configured plugin, validates all profiles and inspects its reported state. Success prints logical bindings and a point-in-time `verified_empty` observation. Errors return a nonzero exit code and a category. Neither command sends a mutation or contacts the reported endpoint. The child runs as trusted user code with its own directory as working directory, only SystemRoot inherited when present and stderr discarded. It is not sandboxed.

## Configuration and upgrades

- [relay.json example](../fixtures/mock-backend/relay.example.json) uses schema 1, up to 256 KiB. Nonempty arrays have unique IDs within each namespace. IDs use 1–80 ASCII letters, digits, underscores or hyphens. Multiple roles can share a route. A route references a profile and sets a positive output cap no greater than its context. The profile selects a model and backend independently. Model keys stay opaque. The plugin validates the settings object, limited to 60,000 bytes. The fixture supports only an integer `lanes` from 1 through 16.
- The single backend entry explicitly selects a plugin ID, a lowercase SHA-256 image digest and a numeric loopback socket with nonzero port. The reported endpoint must match exactly. SHA-256 uses Windows CNG. A read share is held over the final hash check and launch. Use a trusted local directory. An image pin does not authenticate assets, DLLs, directory owners or the distributor.
- Each direct child of `plugins/` must contain a [plugin.json](../fixtures/mock-backend/plugin.json) up to 16 KiB and a directly contained executable named with an ID plus `.exe`. The host limits enabled images to 128 MiB. Malformed entries and duplicate IDs block the registry. Only backend manifests with schema and host API 1 and a protocol range including 1 are accepted. No dependency declarations or implicit migrations are supported. Unknown structured fields fail closed outside opaque settings.
- For changes, close the host, review the replacement and explicit pin, then reopen and revalidate. No hot replacement, automatic trust, automatic upgrade or saved approval for a different image.

## Stdio protocol

Each frame starts with a four-byte big-endian unsigned length followed by 1–65,536 UTF-8 JSON bytes. One call at a time per child. Request IDs are positive, increasing u64 values scoped to that session. A request has exactly `id`, `method` and `params`. The reply echoes the ID with either a typed `result` object or `"error":"rejected"`. Unexpected shapes, lengths or IDs invalidate the session. The CLI allows three seconds per exchange including pipe writes and reads. No process-start or total-command deadline is claimed.

| Method | Parameters | Required result |
| --- | --- | --- |
| hello | `{"min":1,"max":1}` | Matching `plugin`, selected `version` 1 and the same unique `capabilities` set as the manifest, including validate and inspect |
| validate | `model` key, `context` and raw `settings` | `{"valid":true}` for each profile |
| inspect | `{}` | `{"state":"empty","endpoint":"127.0.0.1:12345"}` for the example |
| probe | `{}` | `{"applied":true}` for the optional synthetic operation, only available through the library |

A new supervisor starts blocked. Explicit connect performs one launch attempt, handshake and validation. Only a successful inspection permits a probe. Every probe consumes that observation. A failed exchange drops the session and terminates the owned child. Explicit reconnect still requires fresh inspection. The host never queues a retry. A fresh host starts with the same restrictions and retains no prior operation history.

[Acceptance tests](../tests/acceptance.rs) check the child method trace across crash, timeout, oversized, truncated, malformed, mismatched and rejected replies. They also test a failed reinspection before successful recovery. The fixture records method names only in a private test directory. Its synthetic empty state cannot prove native cancellation, ownership or quiescence. Real mutations still need durable reconciliation and backend-specific evidence in M3.

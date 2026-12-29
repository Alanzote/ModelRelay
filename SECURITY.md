# Security Policy

## Supported Versions

ModelRelay is currently in pre-1.0 development (`0.1.x`). Security fixes are applied to the latest `main` branch and the current minor release line:

| Version | Supported |
| --- | --- |
| `0.1.x` (`main`) | Yes |
| Earlier pre-reset prototypes | No |

## Reporting a Vulnerability

**Please do not report security vulnerabilities in public GitHub issues.**

Use GitHub's **Private Vulnerability Reporting** feature on this repository:

- Go to the **Security** tab -> **Advisories** -> **Report a vulnerability** (https://github.com/Alanzote/ModelRelay/security/advisories/new).

Please include:
- A clear description of the vulnerability and affected component (core proxy, control plane, plugin pinning, transactional config/skill writer, MCP server, or a specific first-party plugin).
- Minimal reproduction steps or a proof of concept.
- Affected OS, Rust version, and `modelrelay --version` output.
- Any suggested remediation or mitigation.

You should expect an initial acknowledgment within 5 business days. Please allow reasonable time for investigation and coordinated disclosure before publishing details.

## Security Model & Trust Boundaries

Understanding ModelRelay's intended trust boundaries helps distinguish security bugs from expected behavior:

- **Loopback-only listener by default:** The OpenAI-compatible HTTP proxy binds strictly to `127.0.0.1` and is unauthenticated for trusted local clients. Exposing the proxy listener to external networks is unsupported. Non-loopback backend endpoints require explicit opt-in (`allow_remote_backend: true` in `config/pins.json`) with a pinned `IP:port` and do not add transport encryption on their own.
- **Trusted user-level plugins (not sandboxed):** Approved plugins execute as normal user-level child processes. ModelRelay defends against accidental or tampered execution by keeping discovery (`modelrelay plugins`, `modelrelay discover`) strictly inert, rejecting symlinks/reparse points, and requiring explicit user approval with exact SHA-256 pinning of both `plugin.json` and the plugin executable in `plugins/pins.json`. Never approve an untrusted third-party plugin.
- **Authenticated local control plane:** CLI and tray communication uses per-run authenticated Windows named pipes (verifying peer PID, creation time, user SID, and executable image) rather than exposing control actions over HTTP.
- **Content-free telemetry & zero unsolicited network calls:** ModelRelay never logs prompts, completions, reasoning text, tool arguments, MCP permits, or credentials to operator logs, journals, diagnostics, or benchmark bundles, and makes zero outbound network calls during normal operation. Release update checks (`modelrelay update check` / Tray *Check Now*) are manual by default, opt-in for periodic check-and-notify (`config/pins.json` `update.auto_check`), and verify Ed25519 signatures against a compiled-in keyring plus archive/per-file SHA-256 digests before requiring explicit user consent to apply.
- **Fail-closed transactional mutations:** External configuration changes (OpenCode provider config, project skills, `.modelrelay/project.json`, login autostart entries) require preview/diff, explicit consent, ownership receipts, conflict detection, symlink/hardlink refusal, and rollback support. ModelRelay never mutates private application databases or requests administrator elevation.

### In-scope vulnerability examples

- Bypassing plugin SHA-256 pinning, manifest validation, or symlink/reparse-point checks.
- Bypassing control-pipe peer authentication or executing unauthorized control actions over HTTP.
- Writing outside intended target paths (path traversal, symlink/hardlink/TOCTOU races) during `provider`, `skills`, `project`, `autostart`, or `mcp` operations.
- Logging or exposing prompts, completions, tool arguments, permits, or secrets in logs, error payloads, or diagnostics exports.
- Bypassing Windows Authenticode / SHA-256 desktop verification (`config/pins.json`).
- Bypassing Ed25519 release-manifest signature verification, anti-rollback enforcement, zip-slip/symlink checks, or `BatchGuard` / idle-relay safety guards during `modelrelay update`.

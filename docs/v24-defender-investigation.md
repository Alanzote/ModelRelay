# v2.4 Windows Defender investigation

2026-12-17, local time UTC-03. **Local investigation closed as a suspected false positive.** This is the project's assessment. Microsoft has not reclassified the original sample. Its files remain quarantined and the local trial does not clear the release for wider distribution.

## Basis for closure

At 15:47 Cargo recompiled the CLI from unchanged source and locked dependencies using the original release command and toolchain. Defender completed two file scans (records 5929–5932) with the same engine and definition versions as the original detection. Both rebuild paths had SHA-256 `7e14a7e7ae80ff5134eed0151b0cb61f85e3d2198f0f0adfeed4f813b8398a84`. A subsequent scan of the installed copy completed at 18:43 (records 5942–5943). The [local pilot](project-skills.md#live-v24-pilot) completed 25 requests. No further ModelRelay detection appeared through 18:57.

The integrity checks and independent source review below support that assessment. The original executable's digest is unavailable, so identical build inputs cannot establish binary identity. No independent clean-host build or vendor analysis was completed. Reopen the investigation on a new detection, unexpected behavior, conflicting provenance or vendor findings.

## Observed events

Windows Defender identified `Trojan:Win32/Bearfoos.B!ml` (2147731849) with engine 1.1.26110.10 and security intelligence 1.467.44.0. Real-time protection was enabled. These are local Defender Operational log records.

| Time | Records | Evidence |
| --- | --- | --- |
| 15:27:10 to 15:27:38 | 5910–5912 | First alert during a PowerShell file check. Defender subsequently listed both running operator and tray-host processes and quarantined the installed CLI. |
| 15:30:05 to 15:30:28 | Quarantine 5915 | Reading the original Cargo release output for a hash triggered detection. Defender refused the read and quarantined the file. |
| 15:32:44 to 15:33:09 | 5917, 5920, 5926 | Targeted file scans detected the staged CLI and Cargo's release dependency-directory CLI. Defender reported successful quarantine of both paths. |

The same targeted scans produced no alert for the backed-up v2.3 CLI or the deployed v2.4 tray launcher. The launcher starts the adjacent CLI. Its scan result cannot clear that CLI. Multiple paths may reference identical bytes or hard links. This is one vendor's verdict, not independent malware classifications.

Defender recorded execution and later reported the threat inactive. The four CLI paths were absent, and port 1236 had no listener. No quarantined file was restored, executed for diagnosis or manually submitted. OS cloud protection remained enabled. No exclusions or protection settings changed.

## Where the build came from

- The release output was dated 15:18:55. Commit `9cf6435` followed at 15:20:22. The deployment step checked the staged and release hashes for equality before copying. It did not retain the digest. The installed file hash check failed. The accessible event records supplied no SHA-256 for the affected binary. Exact identity after installation and reproducibility remain unverified.
- Git object checks passed. The working source and Cargo inputs matched the release commit after line-ending normalization. Cargo listed 13 local Rust source inputs for the main executable. Its release fingerprint recorded no custom Rust flags. No project or ancestor Cargo override file was found. The accessible process logs could not establish the exact linker invocation or all build-time environment variables.
- Against deployed v2.3 revision `9aed578`, the main crate changed six Rust source files. The changes covered timing, diagnostics and skill verification. The manifest and lockfile were unchanged. The diff added no process launcher, shell command, remote endpoint or unsafe block. Existing local process management predates this release. These observations do not identify the detector's trigger.
- All 48 registry packages matched the public [crates.io index](https://index.crates.io/) by exact version and SHA-256. None of those entries were yanked when checked. All cached archives matched those pins. All 2,785 extracted files matched archive contents, with no unexpected files apart from Cargo's cache markers. This checks integrity against published packages, not their behavior.
- The local Rust 1.95.0 x86-64 Windows MSVC toolchain matched the [published Rust distribution](https://static.rust-lang.org/dist/channel-rust-1.95.0.toml). The investigation verified the three package archive digests before comparing one Cargo executable, 11 compiler binaries including the driver, and 44 standard-library artifacts. The rustup executable and both command shims matched the [rustup 1.29.0 checksum](https://static.rust-lang.org/rustup/archive/1.29.0/x86_64-pc-windows-msvc/rustup-init.exe.sha256). Four installed x64 MSVC linker candidates had valid Microsoft signatures. These checks do not attest the complete build host or all intermediate objects.

## Wider release review

Keep quarantine intact. Request a classification review through [Microsoft Security Intelligence](https://www.microsoft.com/en-us/wdsi/filesubmission) with the owner's approval for any external disclosure. Preserve exact build identifiers and any available Defender evidence. A fresh build is a separate artifact. If an independent build is needed, use an isolated trusted system, the reviewed commit, locked dependencies and the same build settings. Record hashes and tool versions before distribution and obtain an independent security review before deployment. Do not use a different binary merely because it receives no alert.

The affected processes' full behavior cannot be determined from file integrity checks.

## Independent review and advisory check

A separate read-only reviewer examined the tracked inputs from `9aed578` through `9cf6435`. It found no new execution path, network destination, credential access, persistence or sensitive payload logging in the change. The review covered source only. No sample was manually submitted for an external verdict.

The dependency review compared the 48 registry packages in the main lockfile with [RustSec database revision 79da0be](https://github.com/RustSec/advisory-db/tree/79da0be5562ad9d0ef2455b2ec0144c376375db4). Of 29 nonwithdrawn advisories matching package names, three include the locked version of `serde_json`. The [CLI](../Cargo.toml) and [native plugin](../plugins/lmstudio-backend/Cargo.toml) both pin 1.0.154 with `raw_value` enabled. This version predates the v2.4 change.

| Advisory | Assessment |
| --- | --- |
| [RUSTSEC-2026-0650](https://rustsec.org/advisories/RUSTSEC-2026-0650.html) | Prioritize this stack exhaustion risk. The proxy parses backend JSON and stream events as `Value`. Treat external inputs as untrusted. |
| [RUSTSEC-2026-0649](https://rustsec.org/advisories/RUSTSEC-2026-0649.html) | The main request path parses raw fields directly from bytes. The specific conversion from a previously parsed map was not identified there. |
| [RUSTSEC-2026-0659](https://rustsec.org/advisories/RUSTSEC-2026-0659.html) | The problem concerns typed boolean map keys. The request field map uses string keys. |

The mock fixture and both historical spike lockfiles also resolve to 1.0.154. No exploit testing was performed. No evidence connects these advisories to the antivirus verdict. Preserve the original inputs for independent comparison. Separately update both production manifests and lockfiles to a reviewed version at least 1.0.157, review the test workspaces before reuse, then rerun the parser, forwarding and plugin suites before release.

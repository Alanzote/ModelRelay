<#
.SYNOPSIS
Unified offline test runner for ModelRelay.

.DESCRIPTION
Default mode runs Rust formatting, strict Clippy, Rust tests, offline builds,
Windows resource checks, and every deterministic suite in tests/offline/.

Optional switches enable additional test tiers:
  -Desktop    Run isolated-control desktop suites (requires job-free Windows desktop)
  -Tray       Include interactive Windows tray menu acceptance (implies -Desktop)
  -Lifetime   Include Windows job breakaway lifetime suite (implies -Desktop)
  -OpenCode   Run opt-in OpenCode binary suites in tests/opencode/
  -Benchmarks Run offline benchmark harness tests in benchmarks/tests/
  -SkipBuild  Skip Cargo check/clippy/test/build steps when iterating on Python tests
#>
[CmdletBinding()]
param(
    [switch] $Desktop,
    [switch] $Tray,
    [switch] $Lifetime,
    [switch] $OpenCode,
    [switch] $Benchmarks,
    [switch] $SkipBuild
)

$ErrorActionPreference = 'Stop'

function Invoke-RelayCargo([string[]] $Options) {
    & cargo @Options
    if ($LASTEXITCODE -ne 0) {
        throw "cargo $($Options -join ' ') exited with $LASTEXITCODE"
    }
}

function Invoke-PythonSuite([string] $Script, [string[]] $ExtraArgs = @()) {
    Write-Output "=== $Script ==="
    & python -B $Script @ExtraArgs
    if ($LASTEXITCODE -ne 0) {
        throw "Suite failed: $Script (exit $LASTEXITCODE)"
    }
}

if ($Tray -or $Lifetime) {
    $Desktop = $true
}

Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    if (-not $SkipBuild) {
        $suites = [ordered]@{
            'Cargo.toml' = 'target'
            'tests/fixtures/mock-backend/Cargo.toml' = 'local/mock-build'
            'plugins/lmstudio-backend/Cargo.toml' = 'local/lmstudio-plugin'
            'plugins/opencode-provider/Cargo.toml' = 'local/opencode-provider-build'
            'plugins/t3-code/Cargo.toml' = 'local/t3-code-build'
        }
        foreach ($manifest in $suites.Keys) {
            $fmtArgs = @('fmt', '--manifest-path', $manifest)
            if ($manifest -eq 'Cargo.toml') { $fmtArgs += '--all' }
            Invoke-RelayCargo ($fmtArgs + @('--', '--check'))
            $common = @('--locked', '--offline', '--manifest-path', $manifest,
                        '--target-dir', $suites[$manifest])
            if ($manifest -eq 'Cargo.toml') { $common += '--workspace' }
            Invoke-RelayCargo (@('check') + $common + '--all-targets')
            Invoke-RelayCargo (@('clippy') + $common + @('--all-targets', '--', '-D', 'warnings'))
            Invoke-RelayCargo (@('test') + $common)
        }
        Invoke-RelayCargo @('build', '--offline', '--locked', '--workspace', '--target-dir', 'target')
        Invoke-RelayCargo @('build', '--offline', '--locked', '--manifest-path',
                            'tests/fixtures/mock-backend/Cargo.toml', '--target-dir', 'local/mock-build')
        Invoke-RelayCargo @('build', '--offline', '--locked', '--manifest-path',
                            'plugins/lmstudio-backend/Cargo.toml', '--target-dir', 'local/lmstudio-plugin',
                            '--bins', '--example', 'lmstudio-fixture')
        Invoke-RelayCargo @('build', '--offline', '--locked', '--manifest-path',
                            'plugins/opencode-provider/Cargo.toml', '--target-dir', 'local/opencode-provider-build')
        Invoke-RelayCargo @('build', '--offline', '--locked', '--manifest-path',
                            'plugins/t3-code/Cargo.toml', '--target-dir', 'local/t3-code-build')
    }

    Write-Output "=== verify modelrelay-cli links zero GUI/tray crates ==="
    $cliTree = (& cargo tree -p modelrelay-cli --offline) -join "`n"
    if ($LASTEXITCODE -ne 0) {
        throw "cargo tree -p modelrelay-cli --offline exited with $LASTEXITCODE"
    }
    foreach ($forbidden in @('egui', 'eframe', 'winit', 'glow', 'rfd', 'modelrelay-tray', 'modelrelay-ui')) {
        if ($cliTree -match "\b$([regex]::Escape($forbidden))\b") {
            throw "modelrelay-cli unexpectedly depends on GUI/tray crate: $forbidden"
        }
    }

    Write-Output "=== tools/version.ps1 -Check ==="
    & ./tools/version.ps1 -Check

    Write-Output "=== tests/offline/windows_resources.ps1 ==="
    & ./tests/offline/windows_resources.ps1

    $offlineSuites = @(
        'tests/offline/simulation.py',
        'tests/offline/native_inspection.py',
        'tests/offline/native_routing.py',
        'tests/offline/supervised.py',
        'tests/offline/http_cancel.py',
        'tests/offline/cold_catalog.py',
        'tests/offline/diagnostics.py',
        'tests/offline/skills_cli.py',
        'tests/offline/autostart_cli.py',
        'tests/offline/mcp_contract.py',
        'tests/offline/provider_and_mcp_acceptance.py',
        'tests/offline/worktree_acceptance.py',
        'tests/offline/benchmark_cli.py',
        'tests/offline/migrate_agent_v3_store_test.py'
    )
    foreach ($suite in $offlineSuites) {
        Invoke-PythonSuite $suite
    }

    if ($Benchmarks) {
        Invoke-PythonSuite 'benchmarks/tests/prefill_offline.py'
        Invoke-PythonSuite 'benchmarks/tests/parallel_compare_offline.py'
    }

    if ($OpenCode) {
        Invoke-PythonSuite 'tests/opencode/opencode_compat.py'
        Invoke-PythonSuite 'tests/opencode/opencode_roles.py'
    }

    if ($Desktop) {
        $isoArgs = @()
        if ($Lifetime) { $isoArgs += '--lifetime' }
        if ($Tray) { $isoArgs += '--tray' }
        Invoke-PythonSuite 'tests/desktop/isolated_controls.py' $isoArgs
        Invoke-PythonSuite 'tests/desktop/operator_deadlines.py'
        Invoke-PythonSuite 'tests/desktop/concurrency.py'
    }
} finally {
    Pop-Location
}

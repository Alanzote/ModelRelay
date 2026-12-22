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
            'fixtures/mock-backend/Cargo.toml' = 'local/mock-build'
            'plugins/lmstudio-backend/Cargo.toml' = 'local/lmstudio-plugin'
        }
        foreach ($manifest in $suites.Keys) {
            Invoke-RelayCargo @('fmt', '--manifest-path', $manifest, '--', '--check')
            $common = @('--locked', '--offline', '--manifest-path', $manifest,
                        '--target-dir', $suites[$manifest])
            if ($manifest -eq 'Cargo.toml') { $common += '--workspace' }
            Invoke-RelayCargo (@('check') + $common + '--all-targets')
            Invoke-RelayCargo (@('clippy') + $common + @('--all-targets', '--', '-D', 'warnings'))
            Invoke-RelayCargo (@('test') + $common)
        }
        Invoke-RelayCargo @('build', '--offline', '--locked', '--workspace', '--target-dir', 'target')
        Invoke-RelayCargo @('build', '--offline', '--locked', '--manifest-path',
                            'fixtures/mock-backend/Cargo.toml', '--target-dir', 'local/mock-build')
        Invoke-RelayCargo @('build', '--offline', '--locked', '--manifest-path',
                            'plugins/lmstudio-backend/Cargo.toml', '--target-dir', 'local/lmstudio-plugin')
        Invoke-RelayCargo @('build', '--offline', '--locked', '--manifest-path',
                            'plugins/lmstudio-backend/Cargo.toml', '--target-dir', 'local/lmstudio-plugin',
                            '--example', 'native-fixture')
        Invoke-RelayCargo @('build', '--offline', '--locked', '--manifest-path',
                            'plugins/lmstudio-backend/Cargo.toml', '--target-dir', 'local/lmstudio-plugin',
                            '--example', 'native-live')
    }

    Write-Output "=== tests/offline/windows_resources.ps1 ==="
    & ./tests/offline/windows_resources.ps1

    $offlineSuites = @(
        'tests/offline/simulation.py',
        'tests/offline/native_inspection.py',
        'tests/offline/native_routing.py',
        'tests/offline/supervised.py',
        'tests/offline/cold_catalog.py',
        'tests/offline/diagnostics.py',
        'tests/offline/skills_cli.py',
        'tests/offline/agent_install.py',
        'tests/offline/agent3.py',
        'tests/offline/agent31.py',
        'tests/offline/agent32.py'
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
        Invoke-PythonSuite 'tests/desktop/concurrency31.py'
    }
} finally {
    Pop-Location
}

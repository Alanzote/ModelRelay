[CmdletBinding()]
param([switch] $IncludeSpikes)

$ErrorActionPreference = 'Stop'
function Invoke-RelayCargo([string[]] $Options) {
    & cargo @Options
    if ($LASTEXITCODE -ne 0) {
        throw "cargo $($Options -join ' ') exited with $LASTEXITCODE"
    }
}

Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $suites = [ordered]@{
        'Cargo.toml' = 'target'
        'fixtures/mock-backend/Cargo.toml' = 'local/mock-build'
        'plugins/lmstudio-backend/Cargo.toml' = 'local/lmstudio-plugin'
    }
    if ($IncludeSpikes) {
        foreach ($name in 'lmstudio-readonly', 'http-transport') {
            $suites["spikes/$name/Cargo.toml"] = "local/$name/target"
        }
    }
    foreach ($manifest in $suites.Keys) {
        Invoke-RelayCargo @('fmt', '--manifest-path', $manifest, '--', '--check')
        $common = @('--locked', '--offline', '--manifest-path', $manifest,
                    '--target-dir', $suites[$manifest])
        if ($manifest -eq 'Cargo.toml') { $common += '--workspace' }
        $modes = @('default')
        if ($manifest -eq 'spikes/http-transport/Cargo.toml') { $modes += 'experimental-harness' }
        foreach ($mode in $modes) {
            $flags = $common
            if ($mode -ne 'default') { $flags += @('--features', $mode) }
            Invoke-RelayCargo (@('check') + $flags + '--all-targets')
            Invoke-RelayCargo (@('clippy') + $flags + @('--all-targets', '--', '-D', 'warnings'))
            Invoke-RelayCargo (@('test') + $flags)
        }
    }
    Invoke-RelayCargo @('build', '--offline', '--locked', '--target-dir', 'target')
    & ./tests/windows_resources.ps1
    & python -B tests/simulation.py
    if ($LASTEXITCODE -ne 0) { throw 'Simulation acceptance failed' }
    Invoke-RelayCargo @('build', '--offline', '--locked', '--manifest-path',
                        'plugins/lmstudio-backend/Cargo.toml', '--target-dir', 'local/lmstudio-plugin')
    & python -B tests/native_inspection.py
    if ($LASTEXITCODE -ne 0) { throw 'Read-only plugin acceptance failed' }
    Invoke-RelayCargo @('build', '--offline', '--locked', '--manifest-path',
                        'plugins/lmstudio-backend/Cargo.toml', '--target-dir', 'local/lmstudio-plugin',
                        '--example', 'native-fixture')
    & python -B tests/native_routing.py
    if ($LASTEXITCODE -ne 0) { throw 'Native routing simulation failed' }
    Invoke-RelayCargo @('build', '--offline', '--locked', '--manifest-path',
                        'plugins/lmstudio-backend/Cargo.toml', '--target-dir', 'local/lmstudio-plugin',
                        '--example', 'native-live')
    & python -B tests/supervised.py
    if ($LASTEXITCODE -ne 0) { throw 'Supervised routing against isolated peer failed' }
    & python -B tests/cold_catalog.py
    if ($LASTEXITCODE -ne 0) { throw 'Native catalog readiness failed' }
    & python -B tests/diagnostics.py
    if ($LASTEXITCODE -ne 0) { throw 'Diagnostics acceptance failed' }
    & python -B tests/operator_cli.py
    if ($LASTEXITCODE -ne 0) { throw 'Operator CLI acceptance failed' }
    & python -B tests/live_cli.py
    if ($LASTEXITCODE -ne 0) { throw 'Direct live CLI acceptance against isolated peer failed' }
    & python -B tests/role_contracts.py
    if ($LASTEXITCODE -ne 0) { throw 'Role release acceptance failed' }
    Invoke-RelayCargo @('build', '--offline', '--locked', '-p', 'modelrelay-verify')
    & python -B tests/verifier26.py
    if ($LASTEXITCODE -ne 0) { throw 'Implementation verifier acceptance failed' }
    & python -B tests/verifier27.py
    if ($LASTEXITCODE -ne 0) { throw 'v2.7 timing acceptance failed' }
    & python -B tests/agent3.py
    if ($LASTEXITCODE -ne 0) { throw 'Alpha agent acceptance failed' }
    & python -B tests/skills3.py
    if ($LASTEXITCODE -ne 0) { throw 'Alpha migration failed' }
    & python -B tests/skills_cli.py
    if ($LASTEXITCODE -ne 0) { throw 'Project skill management failed' }
    & python -B tests/receipts.py
    if ($LASTEXITCODE -ne 0) { throw 'Role receipt acceptance failed' }
    & python -B tests/m4_window.py
    if ($LASTEXITCODE -ne 0) { throw 'M4 loopback window acceptance failed' }
} finally {
    Pop-Location
}

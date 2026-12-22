[CmdletBinding()]
param()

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
    & python -B tests/agent3.py
    if ($LASTEXITCODE -ne 0) { throw 'Agent v3 acceptance failed' }
    & python -B tests/agent31.py
    if ($LASTEXITCODE -ne 0) { throw 'Agent v3.1 acceptance failed' }
    & python -B tests/agent32.py
    if ($LASTEXITCODE -ne 0) { throw 'Agent v3.2 acceptance failed' }
    & python -B tests/skills3.py
    if ($LASTEXITCODE -ne 0) { throw 'Alpha migration failed' }
    & python -B tests/skills32.py
    if ($LASTEXITCODE -ne 0) { throw 'v3.2 skills acceptance failed' }
    & python -B tests/skills_cli.py
    if ($LASTEXITCODE -ne 0) { throw 'Project skill management failed' }
} finally {
    Pop-Location
}

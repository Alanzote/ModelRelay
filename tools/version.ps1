<#
.SYNOPSIS
Inspect, validate, or bump ModelRelay workspace and first-party plugin versions.

.DESCRIPTION
Enforces ModelRelay's SemVer 2.0.0 versioning invariants:
- Workspace crates under crates/ inherit [workspace.package].version via `version.workspace = true`
  (except crates/modelrelay-plugin-sdk, whose standalone `version` must match the workspace version
  because independently compiled plugins depend on it by path).
- Each first-party plugin (and mock-backend fixture) owns an independent SemVer in its Cargo.toml
  that must match every manifest JSON (`plugin.json`, `observer.json`, `fixture.json`) in that folder.
- Production Rust source and skill templates must contain zero legacy `v3-alpha`, `agent-v3`,
  `ModelRelay v3.`, or `READY v3.` identifiers.

.EXAMPLE
./tools/version.ps1 -Show
./tools/version.ps1 -Check
./tools/version.ps1 -Set 0.2.0 -Target workspace
./tools/version.ps1 -Set 0.2.0 -Target lmstudio
#>
[CmdletBinding(DefaultParameterSetName = 'Show')]
param(
    [Parameter(ParameterSetName = 'Show')]
    [switch] $Show,

    [Parameter(ParameterSetName = 'Check', Mandatory)]
    [switch] $Check,

    [Parameter(ParameterSetName = 'Set', Mandatory)]
    [string] $Set,

    [Parameter(ParameterSetName = 'Set')]
    [ValidateSet('workspace', 'lmstudio', 'opencode', 't3-code', 'mock-backend')]
    [string] $Target = 'workspace'
)

$ErrorActionPreference = 'Stop'
$RepoRoot = Split-Path -Parent $PSScriptRoot
$SemVerPattern = '^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*)(?:\.(?:0|[1-9]\d*|\d*[A-Za-z-][0-9A-Za-z-]*))*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$'

$Plugins = [ordered]@{
    'lmstudio' = @{
        Cargo = 'plugins/lmstudio-backend/Cargo.toml'
        Manifests = @(
            'plugins/lmstudio-backend/plugin.json',
            'plugins/lmstudio-backend/observer.json',
            'plugins/lmstudio-backend/fixture.json'
        )
    }
    'opencode' = @{
        Cargo = 'plugins/opencode-provider/Cargo.toml'
        Manifests = @('plugins/opencode-provider/plugin.json')
    }
    't3-code' = @{
        Cargo = 'plugins/t3-code/Cargo.toml'
        Manifests = @('plugins/t3-code/plugin.json')
    }
    'mock-backend' = @{
        Cargo = 'tests/fixtures/mock-backend/Cargo.toml'
        Manifests = @(
            'tests/fixtures/mock-backend/plugin.json',
            'tests/fixtures/mock-backend/bench-plugin.json'
        )
    }
}

function Assert-SemVer([string] $Value, [string] $Context) {
    if ($Value -cnotmatch $SemVerPattern) {
        throw "Invalid SemVer '$Value' in $Context"
    }
}

function Read-CargoVersion([string] $RelPath) {
    $raw = Get-Content -LiteralPath (Join-Path $RepoRoot $RelPath) -Raw
    if ($raw -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
        throw "Missing package version in $RelPath"
    }
    return $Matches[1]
}

function Compute-BuildVersion([string] $PkgVersion, [string] $TagPrefix) {
    $sha = (& git -C $RepoRoot rev-parse --short=7 HEAD 2>$null)
    if ($LASTEXITCODE -ne 0 -or -not $sha) { return $PkgVersion }
    $sha = $sha.Trim()
    $dirty = ((& git -C $RepoRoot status --porcelain 2>$null) -join "`n").Trim().Length -gt 0
    $tags = & git -C $RepoRoot tag --points-at HEAD 2>$null
    $exactTag = ($tags | Where-Object { $_.Trim() -ceq "$TagPrefix$PkgVersion" }).Count -gt 0
    if ($exactTag -and -not $dirty) { return $PkgVersion }
    if ($dirty) { return "$PkgVersion+g$sha.dirty" }
    return "$PkgVersion+g$sha"
}

if ($PSCmdlet.ParameterSetName -eq 'Set') {
    Assert-SemVer $Set '-Set'
    if ($Target -eq 'workspace') {
        foreach ($rel in @('Cargo.toml', 'crates/modelrelay-plugin-sdk/Cargo.toml')) {
            $full = Join-Path $RepoRoot $rel
            $raw = Get-Content -LiteralPath $full -Raw
            $updated = [regex]::Replace($raw, '(?m)^(version\s*=\s*")[^"]+(")', "`${1}$Set`${2}", 1)
            if ($updated -eq $raw) {
                Write-Output "unchanged: $rel (already $Set)"
            } else {
                [IO.File]::WriteAllText($full, $updated)
                Write-Output "updated:   $rel -> $Set"
            }
        }
        Write-Output "Next: refresh Cargo.lock offline with 'cargo check --offline --workspace' and update CHANGELOG.md."
    } else {
        $spec = $Plugins[$Target]
        $cargoFull = Join-Path $RepoRoot $spec.Cargo
        $raw = Get-Content -LiteralPath $cargoFull -Raw
        $updated = [regex]::Replace($raw, '(?m)^(version\s*=\s*")[^"]+(")', "`${1}$Set`${2}", 1)
        [IO.File]::WriteAllText($cargoFull, $updated)
        Write-Output "updated:   $($spec.Cargo) -> $Set"
        foreach ($mRel in $spec.Manifests) {
            $mFull = Join-Path $RepoRoot $mRel
            $mRaw = Get-Content -LiteralPath $mFull -Raw
            $mUpdated = [regex]::Replace($mRaw, '("version"\s*:\s*")[^"]+(")', "`${1}$Set`${2}", 1)
            if ($mUpdated -eq $mRaw -and $mRaw -notmatch '"version"\s*:\s*"') {
                throw "Manifest $mRel is missing a version field"
            }
            [IO.File]::WriteAllText($mFull, $mUpdated)
            Write-Output "updated:   $mRel -> $Set"
        }
        Write-Output "Next: rebuild plugin '$Target' and refresh plugins/pins.json on deployment."
    }
    exit 0
}

$workspaceVersion = Read-CargoVersion 'Cargo.toml'
$sdkVersion = Read-CargoVersion 'crates/modelrelay-plugin-sdk/Cargo.toml'

if ($PSCmdlet.ParameterSetName -eq 'Show') {
    $buildVer = Compute-BuildVersion $workspaceVersion 'v'
    Write-Output "workspace            $workspaceVersion (build: $buildVer)"
    Write-Output "modelrelay-plugin-sdk $sdkVersion"
    foreach ($id in $Plugins.Keys) {
        $v = Read-CargoVersion $Plugins[$id].Cargo
        Write-Output ("plugin/{0,-13} {1}" -f $id, $v)
    }
    exit 0
}

# -Check mode
$errors = [System.Collections.Generic.List[string]]::new()
try { Assert-SemVer $workspaceVersion 'Cargo.toml' } catch { $errors.Add($_.Exception.Message) }
try { Assert-SemVer $sdkVersion 'crates/modelrelay-plugin-sdk/Cargo.toml' } catch { $errors.Add($_.Exception.Message) }
if ($sdkVersion -cne $workspaceVersion) {
    $errors.Add("crates/modelrelay-plugin-sdk/Cargo.toml version ($sdkVersion) != root workspace version ($workspaceVersion)")
}

Get-ChildItem -LiteralPath (Join-Path $RepoRoot 'crates') -Directory | ForEach-Object {
    if ($_.Name -eq 'modelrelay-plugin-sdk') { return }
    $manifest = Join-Path $_.FullName 'Cargo.toml'
    $raw = Get-Content -LiteralPath $manifest -Raw
    if ($raw -notmatch '(?m)^version\.workspace\s*=\s*true\s*$') {
        $errors.Add("crates/$($_.Name)/Cargo.toml must inherit version.workspace = true")
    }
}

foreach ($id in $Plugins.Keys) {
    $spec = $Plugins[$id]
    $cargoVer = Read-CargoVersion $spec.Cargo
    try { Assert-SemVer $cargoVer $spec.Cargo } catch { $errors.Add($_.Exception.Message) }
    foreach ($mRel in $spec.Manifests) {
        $mJson = Get-Content -LiteralPath (Join-Path $RepoRoot $mRel) -Raw | ConvertFrom-Json
        if (-not $mJson.version) {
            $errors.Add("$mRel is missing required 'version' field")
        } elseif ($mJson.version -cne $cargoVer) {
            $errors.Add("$mRel version ($($mJson.version)) != $($spec.Cargo) version ($cargoVer)")
        } else {
            try { Assert-SemVer $mJson.version $mRel } catch { $errors.Add($_.Exception.Message) }
        }
    }
}

$legacyPattern = 'v3-alpha|agent-v3|ModelRelay v3\.|READY v3\.|READY Architect v3\.'
$prodFiles = Get-ChildItem -Path (Join-Path $RepoRoot 'crates'), (Join-Path $RepoRoot 'plugins') -Recurse -File -Include *.rs,*.md,*.json |
    Where-Object { $_.FullName -notmatch '\\(target|fixtures)\\' }
foreach ($f in $prodFiles) {
    $hits = Select-String -LiteralPath $f.FullName -Pattern $legacyPattern
    foreach ($h in $hits) {
        $rel = $f.FullName.Substring($RepoRoot.Length + 1)
        $errors.Add("Legacy version identifier in ${rel}:$($h.LineNumber): $($h.Line.Trim())")
    }
}

if ($errors.Count -gt 0) {
    foreach ($e in $errors) { Write-Error $e -ErrorAction Continue }
    throw "Version consistency check failed with $($errors.Count) error(s)"
}

Write-Output "Version consistency OK: workspace=$workspaceVersion, sdk=$sdkVersion, plugins=$($Plugins.Keys.Count) verified, 0 legacy identifiers"

# Read version details and ask the Windows shell for icons without starting either app.
[CmdletBinding()]
param([string]$Directory = 'target/debug')

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
if (-not ('RelayShellIcons' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class RelayShellIcons {
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    public static extern int SHDefExtractIconW(string path, int index, uint flags,
        out IntPtr large, IntPtr small, uint size);
    [DllImport("user32.dll")]
    public static extern bool DestroyIcon(IntPtr icon);
}
'@
}

function Get-Sha256HexFromStream([IO.Stream]$Stream) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        return ([BitConverter]::ToString($sha.ComputeHash($Stream)) -replace '-', '')
    } finally {
        $sha.Dispose()
    }
}

function Get-Sha256HexFromFile([string]$Path) {
    $fs = [IO.File]::OpenRead($Path)
    try {
        return Get-Sha256HexFromStream $fs
    } finally {
        $fs.Dispose()
    }
}

function Read-RelayIconDigest([string]$Path, [int]$Size, [int]$Group = 0) {
    $handle = [IntPtr]::Zero
    # Zero selects the default application icon. Negative indexes request a specific resource ID.
    $result = [RelayShellIcons]::SHDefExtractIconW($Path, -$Group, 0, [ref]$handle, [IntPtr]::Zero, $Size)
    if ($result -ne 0 -or $handle -eq [IntPtr]::Zero) { throw "No $Size px icon group $Group for $Path" }
    try {
        $icon = [Drawing.Icon]::FromHandle($handle)
        $bitmap = $icon.ToBitmap()
        $stream = New-Object IO.MemoryStream
        try {
            if ($bitmap.Width -ne $Size -or $bitmap.Height -ne $Size) { throw "Incorrect icon size for $Path" }
            if ($bitmap.GetPixel(0, 0).A -ne 0 -or $bitmap.GetPixel($Size/2, $Size/2).A -lt 240) {
                throw "Unexpected icon transparency at $Size px for $Path"
            }
            if ($Group -gt 0) {
                # Sample the left white stem and the cyan diagonal away from antialiased edges.
                $stem = $bitmap.GetPixel([int][Math]::Floor($Size * 0.24), $Size/2)
                $fold = $bitmap.GetPixel([int][Math]::Floor($Size * 0.60), [int][Math]::Floor($Size * 0.47))
                if ($stem.R -lt 240 -or $stem.G -lt 240 -or $stem.B -lt 240 -or
                    $fold.R -gt 125 -or $fold.G -lt 200 -or $fold.B -lt 230) {
                    throw "Missing two-tone M at $Size px in group $Group"
                }
            }
            $bitmap.Save($stream, [Drawing.Imaging.ImageFormat]::Png)
            $stream.Position = 0
            return Get-Sha256HexFromStream $stream
        } finally {
            $stream.Dispose()
            $bitmap.Dispose()
            $icon.Dispose()
        }
    } finally {
        [void][RelayShellIcons]::DestroyIcon($handle)
    }
}

function Read-ManifestVersion([string]$CargoPath) {
    $raw = Get-Content -LiteralPath $CargoPath -Raw
    if ($raw -notmatch '(?m)^version\s*=\s*"((\d+\.\d+\.\d+)(?:-[0-9A-Za-z.-]+)?)"') {
        throw "Missing package version in $CargoPath"
    }
    return @{ Full = $Matches[1]; Numeric = "$($Matches[2]).0" }
}

function Assert-PeVersion([string]$ExePath, [string]$Description, [hashtable]$VersionInfo) {
    $name = [IO.Path]::GetFileName($ExePath)
    $details = [Diagnostics.FileVersionInfo]::GetVersionInfo($ExePath)
    $expected = @{
        ProductName = 'ModelRelay'
        FileDescription = $Description
        OriginalFilename = $name
        InternalName = [IO.Path]::GetFileNameWithoutExtension($name)
        FileVersion = $VersionInfo.Full
        ProductVersion = $VersionInfo.Full
    }
    foreach ($key in $expected.Keys) {
        if ($details.$key -cne $expected[$key]) {
            throw "$name $key mismatch (got '$($details.$key)', expected '$($expected[$key])')"
        }
    }
    foreach ($kind in 'File', 'Product') {
        $parts = foreach ($part in 'Major', 'Minor', 'Build', 'Private') {
            $details.($kind + $part + 'Part')
        }
        if (($parts -join '.') -ne $VersionInfo.Numeric) {
            throw "$name numeric $kind version mismatch (got '$($parts -join '.')', expected '$($VersionInfo.Numeric)')"
        }
    }
}

$repoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
$coreVer = Read-ManifestVersion (Join-Path $repoRoot 'Cargo.toml')
$names = [ordered]@{
    'modelrelay.exe' = 'ModelRelay command-line interface'
    'modelrelay-tray.exe' = 'ModelRelay tray companion'
}
$sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256
# Shell extraction can scale a missing size. Check the source frames independently.
$ico = [IO.File]::ReadAllBytes((Join-Path $repoRoot 'resources/windows/modelrelay.ico'))
if ([BitConverter]::ToUInt32($ico, 0) -ne 65536 -or [BitConverter]::ToUInt16($ico, 4) -ne $sizes.Count) {
    throw 'Invalid application icon directory'
}
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $entry = 6 + 16 * $i
    $size = $sizes[$i]
    if ($ico[$entry] -ne ($size % 256) -or $ico[$entry + 1] -ne ($size % 256) -or
        [BitConverter]::ToUInt16($ico, $entry + 6) -ne 32) {
        throw "Missing 32-bit $size px frame"
    }
}
$artwork = @{}
foreach ($name in $names.Keys) {
    $path = (Resolve-Path -LiteralPath (Join-Path $Directory $name)).Path
    Assert-PeVersion $path $names[$name] $coreVer
    foreach ($size in $sizes) {
        $digest = Read-RelayIconDigest $path $size
        if ($artwork.ContainsKey($size) -and $artwork[$size] -ne $digest) { throw "Different icons at $size px" }
        $artwork[$size] = $digest
    }
    Write-Output "$name $($coreVer.Full) | $($sizes.Count) shell sizes | SHA-256 $(Get-Sha256HexFromFile $path)"
}

$hostPath = (Resolve-Path -LiteralPath (Join-Path $Directory 'modelrelay-tray.exe')).Path
foreach ($size in 16, 20, 24, 32, 40, 48, 64) {
    $states = foreach ($group in 1..5) { Read-RelayIconDigest $hostPath $size $group }
    if ($states[0] -ne $artwork[$size] -or ($states | Sort-Object -Unique).Count -ne 5) {
        throw "Expected the application icon and four distinct tray variants at $size px"
    }
}
Write-Output 'Five tray states verified at seven sizes'

# Verify first-party plugin PE VERSIONINFO (either deployed under <Directory>/plugins/ or from local build dirs).
$pluginSpecs = @(
    @{ Id = 'lmstudio'; Exe = 'lmstudio-backend.exe'; Desc = 'ModelRelay LM Studio backend plugin'; Cargo = 'plugins/lmstudio-backend/Cargo.toml'; BuildDir = 'local/lmstudio-plugin' },
    @{ Id = 'lmstudio-observer'; Exe = 'lmstudio-observer.exe'; Desc = 'ModelRelay LM Studio observer plugin'; Cargo = 'plugins/lmstudio-backend/Cargo.toml'; BuildDir = 'local/lmstudio-plugin'; OptionalInDeployed = $true },
    @{ Id = 'opencode'; Exe = 'opencode-provider.exe'; Desc = 'ModelRelay OpenCode provider plugin'; Cargo = 'plugins/opencode-provider/Cargo.toml'; BuildDir = 'local/opencode-provider-build' },
    @{ Id = 't3-code'; Exe = 't3-code.exe'; Desc = 'ModelRelay T3 Code platform plugin'; Cargo = 'plugins/t3-code/Cargo.toml'; BuildDir = 'local/t3-code-build' }
)

$normDir = $Directory.Replace('\', '/').TrimEnd('/')
$deployedPlugins = Join-Path $Directory 'plugins'
$profile = if ($normDir -match '/(debug|release)$') { $Matches[1] } else { $null }
$checkedPlugins = 0

foreach ($spec in $pluginSpecs) {
    $pVer = Read-ManifestVersion (Join-Path $repoRoot $spec.Cargo)
    $candidate = $null
    if (Test-Path -LiteralPath $deployedPlugins) {
        $depPath = Join-Path (Join-Path $deployedPlugins $spec.Id) $spec.Exe
        if (Test-Path -LiteralPath $depPath) {
            $candidate = (Resolve-Path -LiteralPath $depPath).Path
        } elseif (-not $spec.OptionalInDeployed) {
            throw "Missing deployed plugin binary: $depPath"
        }
    } elseif ($profile) {
        $buildPath = Join-Path (Join-Path (Join-Path $repoRoot $spec.BuildDir) $profile) $spec.Exe
        if (Test-Path -LiteralPath $buildPath) {
            $candidate = (Resolve-Path -LiteralPath $buildPath).Path
        } elseif ($profile -eq 'debug') {
            throw "Missing built plugin binary: $buildPath"
        }
    }
    if ($candidate) {
        Assert-PeVersion $candidate $spec.Desc $pVer
        Write-Output "$($spec.Exe) $($pVer.Full) | PE VERSIONINFO verified | SHA-256 $(Get-Sha256HexFromFile $candidate)"
        $checkedPlugins++
    }
}
if ($checkedPlugins -gt 0) {
    Write-Output "Verified $checkedPlugins first-party plugin executable(s)"
}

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

function Read-RelayIconDigest([string]$Path, [int]$Size) {
    $handle = [IntPtr]::Zero
    $result = [RelayShellIcons]::SHDefExtractIconW($Path, 0, 0, [ref]$handle, [IntPtr]::Zero, $Size)
    if ($result -ne 0 -or $handle -eq [IntPtr]::Zero) { throw "No $Size px icon for $Path" }
    try {
        $icon = [Drawing.Icon]::FromHandle($handle)
        $bitmap = $icon.ToBitmap()
        $stream = New-Object IO.MemoryStream
        try {
            if ($bitmap.Width -ne $Size -or $bitmap.Height -ne $Size) { throw "Incorrect icon size for $Path" }
            if ($bitmap.GetPixel(0, 0).A -ne 0 -or $bitmap.GetPixel($Size/2, $Size/2).A -lt 240) {
                throw "Unexpected icon transparency at $Size px for $Path"
            }
            $bitmap.Save($stream, [Drawing.Imaging.ImageFormat]::Png)
            $stream.Position = 0
            return (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash
        } finally {
            $stream.Dispose()
            $bitmap.Dispose()
            $icon.Dispose()
        }
    } finally {
        [void][RelayShellIcons]::DestroyIcon($handle)
    }
}

$manifest = Get-Content -LiteralPath (Join-Path $PSScriptRoot '../Cargo.toml') -Raw
if ($manifest -notmatch '(?m)^version\s*=\s*"(\d+\.\d+\.\d+)"') { throw 'Missing package version' }
$version = $Matches[1]
$names = [ordered]@{
    'modelrelay.exe' = 'ModelRelay command-line interface'
    'modelrelay-tray.exe' = 'ModelRelay tray launcher'
}
$sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256
# Shell extraction can scale a missing size. Check the source frames independently.
$ico = [IO.File]::ReadAllBytes((Join-Path $PSScriptRoot '../resources/windows/modelrelay.ico'))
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
    $details = [Diagnostics.FileVersionInfo]::GetVersionInfo($path)
    $expected = @{
        ProductName = 'ModelRelay'
        FileDescription = $names[$name]
        OriginalFilename = $name
        InternalName = [IO.Path]::GetFileNameWithoutExtension($name)
        FileVersion = $version
        ProductVersion = $version
    }
    foreach ($key in $expected.Keys) {
        if ($details.$key -cne $expected[$key]) { throw "$name $key mismatch ($($details.$key))" }
    }
    foreach ($kind in 'File', 'Product') {
        $parts = foreach ($part in 'Major', 'Minor', 'Build', 'Private') {
            $details.($kind + $part + 'Part')
        }
        if (($parts -join '.') -ne "$version.0") { throw "$name numeric $kind version mismatch" }
    }
    foreach ($size in $sizes) {
        $digest = Read-RelayIconDigest $path $size
        if ($artwork.ContainsKey($size) -and $artwork[$size] -ne $digest) { throw "Different icons at $size px" }
        $artwork[$size] = $digest
    }
    Write-Output "$name $version | $($sizes.Count) shell sizes | SHA-256 $((Get-FileHash -LiteralPath $path).Hash)"
}

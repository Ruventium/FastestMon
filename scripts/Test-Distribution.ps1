#Requires -Version 7.0
# Use a known list of names. Never use a path supplied by a downloaded manifest.
param([Parameter(Mandatory)][string]$Directory)
$ErrorActionPreference = 'Stop'
$version = (Select-String -LiteralPath "$PSScriptRoot/../Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"').Matches.Groups[1].Value
$prefix = "FastestMon-$version"
$expected = @("$prefix-source.zip", "$prefix-windows-x64-portable.zip",
              "$prefix-windows-x64-setup.exe", 'FastestMon-Diagnostics.exe')
$items = @(Get-ChildItem -LiteralPath $Directory -Force)
if ($items.Count -ne 5 -or (Compare-Object ($expected + 'SHA256SUMS.txt') $items.Name -CaseSensitive)) {
    throw 'Unexpected distribution contents'
}
foreach ($item in $items) {
    if ($item.PSIsContainer -or $item.LinkType) { throw "Expected regular file: $($item.Name)" }
}
$lines = @(Get-Content -LiteralPath (Join-Path $Directory 'SHA256SUMS.txt'))
if ($lines.Count -ne $expected.Count) { throw 'Expected four checksums' }
foreach ($name in $expected) {
    $hash = (Get-FileHash -LiteralPath (Join-Path $Directory $name) -Algorithm SHA256).Hash
    if ("$hash  $name" -notin $lines) { throw "Checksum mismatch for $name" }
}
Write-Output "Verified four files for $version"

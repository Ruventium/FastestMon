[CmdletBinding()]
param(
    [string] $Configuration = 'release',
    [string] $OutputRoot
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (!$OutputRoot) { $OutputRoot = Join-Path $root 'dist' }
$exe = Join-Path $root "target/$Configuration/FastestMon.exe"
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) {
    throw "Build the application first. Missing $exe"
}

$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches.Groups[1].Value
if (!$version) { throw 'Could not read the package version from Cargo.toml.' }
$name = "FastestMon-$version-windows-x64-portable"
$destination = Join-Path $OutputRoot $name
$stage = Join-Path $OutputRoot (".$name-" + [guid]::NewGuid().ToString('N'))
$archiveStage = Join-Path $OutputRoot (".$name-archive-" + [guid]::NewGuid().ToString('N'))

try {
    New-Item -ItemType Directory -Path $stage -Force | Out-Null
    Copy-Item -LiteralPath $exe -Destination (Join-Path $stage 'FastestMon.exe')
    New-Item -ItemType File -Path (Join-Path $stage 'portable.flag') | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $stage 'docs') -Force | Out-Null
    foreach ($file in 'README.md','README.ru.md','SECURITY.md','CONTRIBUTING.md','CHANGELOG.md','LICENSE','THIRD-PARTY-NOTICES.txt') {
        $source = Join-Path $root $file
        if (!(Test-Path -LiteralPath $source -PathType Leaf)) { throw "Required release file is missing: $file" }
        Copy-Item -LiteralPath $source -Destination $stage
    }
    foreach ($file in 'docs/GUIDE.md','docs/TESTING.md','docs/RESULTS.md','docs/DEVELOPMENT.md','docs/ROADMAP.md','docs/FEATURE_MATRIX.md') {
        $source = Join-Path $root $file
        if (!(Test-Path -LiteralPath $source -PathType Leaf)) { throw "Required release file is missing: $file" }
        Copy-Item -LiteralPath $source -Destination (Join-Path $stage 'docs')
    }
    New-Item -ItemType Directory -Path $OutputRoot -Force | Out-Null
    New-Item -ItemType Directory -Path $destination -Force | Out-Null
    # A tester can keep an identical portable build open while we package it.
    # Build the archive exclusively from staging, never from live user files.
    foreach ($item in Get-ChildItem -LiteralPath $stage -File -Recurse) {
        $rel = $item.FullName.Substring($stage.Length).TrimStart('\','/')
        $existing = Join-Path $destination $rel
        $parent = Split-Path -Parent $existing
        if (!(Test-Path -LiteralPath $parent)) { New-Item -ItemType Directory -Path $parent -Force | Out-Null }
        if ((Test-Path -LiteralPath $existing -PathType Leaf) -and
            (Get-FileHash -LiteralPath $existing).Hash -eq (Get-FileHash -LiteralPath $item.FullName).Hash) { continue }
        Copy-Item -LiteralPath $item.FullName -Destination $existing -Force
    }
    $archive = "$destination.zip"
    Copy-Item -LiteralPath $stage -Destination $archiveStage -Recurse
    Compress-Archive -Path (Join-Path $archiveStage '*') -DestinationPath $archive -Force
    Get-FileHash -LiteralPath $archive -Algorithm SHA256
    Write-Output "Portable folder: $destination"
    Write-Output "Portable archive: $archive"
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
    if (Test-Path -LiteralPath $archiveStage) { Remove-Item -LiteralPath $archiveStage -Recurse -Force }
}

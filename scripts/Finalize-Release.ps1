#Requires -Version 7.0
# Freeze exactly the tested executable. Never rebuild between the game
# measurement and verifying the final portable/installer hashes.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^[A-Fa-f0-9]{64}$')][string]$TestedHash,
    [switch]$Install, [string]$UpgradeFrom
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'dist'
$version = (Select-String -Path "$root/Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"').Matches.Groups[1].Value
$prefix = "FastestMon-$version"
$release = Join-Path $dist $prefix
if(Test-Path -LiteralPath $release){throw "Release folder exists. Preserve it and choose a new version."}
if($UpgradeFrom -and !$Install){throw 'UpgradeFrom requires Install.'}
$exe = Join-Path $root 'target/release/FastestMon.exe'
function Assert-TestedBinary {
    if((Get-Item $exe).VersionInfo.ProductVersion -ne $version -or (Get-FileHash $exe).Hash -ne $TestedHash){
        throw 'Version or executable hash differs from the tested build.'
    }
}
Assert-TestedBinary
foreach($script in 'Package-Portable','Build-Installer','Package-Source','Test-Panel'){
    & pwsh -NoProfile -File "$PSScriptRoot/$script.ps1"
    if($LASTEXITCODE){throw "$script failed"}
}
& "$PSScriptRoot/Test-Release.ps1" -Install:$Install -UpgradeFrom $UpgradeFrom
Assert-TestedBinary
$stage=New-Item -ItemType Directory -Path "$dist/.stage-$([guid]::NewGuid())"
$checksums=Get-Content "$dist/$prefix-SHA256SUMS.txt"
if ($checksums.Count -ne 3) {throw 'Unexpected distribution contents'}
foreach($suffix in 'source.zip','windows-x64-setup.exe','windows-x64-portable.zip'){
    $name="$prefix-$suffix"
    $copy=Copy-Item -LiteralPath "$dist/$name" -Destination $stage.FullName -PassThru
    if ("$((Get-FileHash -LiteralPath $copy.FullName).Hash)  $name" -notin $checksums) {
        throw "Hash mismatch in staged $name"
    }
}
$checksums | Set-Content "$stage/SHA256SUMS.txt" -Encoding ascii
# A single directory rename prevents a partially copied release appearing ready.
[IO.Directory]::Move($stage.FullName,$release)
Write-Output "Release verified in $release"

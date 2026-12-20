# Freeze exactly the tested executable. Never rebuild between the game
# measurement and verifying the final portable/installer hashes.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidatePattern('^[A-Fa-f0-9]{64}$')][string]$TestedHash,
    [switch]$Install, [string]$UpgradeFrom
)
$ErrorActionPreference = 'Stop'
$ps = if (Get-Command pwsh -ErrorAction SilentlyContinue) { 'pwsh' } else { 'powershell' }
[string[]]$psArgs = if ($ps -eq 'pwsh') { @('-NoProfile') } else { @('-NoProfile', '-ExecutionPolicy', 'Bypass') }
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'dist'
$version = (Select-String -Path "$root/Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"').Matches.Groups[1].Value
$prefix = "FastestMon-$version"
$release = Join-Path $dist $prefix
if(Test-Path -LiteralPath $release){throw "Release folder exists. Preserve it and choose a new version."}
if($UpgradeFrom -and !$Install){throw 'UpgradeFrom requires Install.'}
$exe = Join-Path $root 'target/release/FastestMon.exe'
$diagnostics = Join-Path $root 'target/release/FastestMon-Diagnostics.exe'
$diagnosticHash = (Get-FileHash -LiteralPath $diagnostics).Hash
function Assert-TestedBinary {
    if ((Get-Item $diagnostics).VersionInfo.ProductVersion -ne $version -or
        (Get-FileHash -LiteralPath $diagnostics).Hash -ne $diagnosticHash) {
        throw 'Diagnostics changed or has the wrong version'
    }
    if((Get-Item $exe).VersionInfo.ProductVersion -ne $version -or (Get-FileHash $exe).Hash -ne $TestedHash){
        throw 'Version or executable hash differs from the tested build.'
    }
}
Assert-TestedBinary
foreach($script in 'Package-Portable','Build-Installer','Package-Source','Test-Panel'){
    $options = @(if ($script -eq 'Package-Source') { '-IncludeDiagnostics' })
    & $ps @psArgs -File "$PSScriptRoot/$script.ps1" @options
    if($LASTEXITCODE){throw "$script failed"}
    if ($script -eq 'Build-Installer') {
        $setupHash = (Get-FileHash -LiteralPath "$dist/$prefix-windows-x64-setup.exe").Hash
        & "$PSScriptRoot/Generate-WingetManifest.ps1" -Version $version -InstallerSha256 $setupHash -DualScope
    }
}
& "$PSScriptRoot/Test-Docs.ps1" -Archives
& $ps @psArgs -File "$PSScriptRoot/Test-Diagnostics.ps1" -Standalone -RequireFrames
if ($LASTEXITCODE) { throw 'Standalone diagnostics failed' }
& "$PSScriptRoot/Test-Release.ps1" -Install:$Install -UpgradeFrom $UpgradeFrom
Assert-TestedBinary
$stage=New-Item -ItemType Directory -Path "$dist/.stage-$([guid]::NewGuid())"
foreach ($name in "$prefix-source.zip","$prefix-windows-x64-setup.exe","$prefix-windows-x64-portable.zip","FastestMon-Diagnostics.exe") {
    Copy-Item -LiteralPath "$dist/$name" -Destination $stage.FullName
}
Copy-Item -LiteralPath "$dist/$prefix-SHA256SUMS.txt" -Destination "$stage/SHA256SUMS.txt"
& "$PSScriptRoot/Test-Distribution.ps1" -Directory $stage.FullName
if ((Get-FileHash -LiteralPath "$stage/FastestMon-Diagnostics.exe").Hash -ne $diagnosticHash) {
    throw 'Staged diagnostics differ from the tested build'
}
# A single directory rename prevents a partially copied release appearing ready.
[IO.Directory]::Move($stage.FullName,$release)
Write-Output "Package integrity verified in $release"

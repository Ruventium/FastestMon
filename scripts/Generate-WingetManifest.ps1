# Generate Winget 1.6.0 manifests for a published FastestMon setup release.
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$InstallerSha256,
    [switch]$DualScope
)
$ErrorActionPreference = 'Stop'
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Expected X.Y.Z version, got $Version" }
if ($InstallerSha256 -notmatch '^[A-Fa-f0-9]{64}$') { throw 'Expected 64-char SHA-256 hex string' }

$sha = $InstallerSha256.ToUpperInvariant()
$root = Split-Path -Parent $PSScriptRoot
$out = Join-Path $root 'packaging\winget'
New-Item -ItemType Directory -Force $out | Out-Null
$url = "https://github.com/Ruventium/FastestMon/releases/download/v$Version/FastestMon-$Version-windows-x64-setup.exe"
$notes = "https://github.com/Ruventium/FastestMon/releases/tag/v$Version"

@"
PackageIdentifier: Ruventium.FastestMon
PackageVersion: $Version
DefaultLocale: en-US
ManifestType: version
ManifestVersion: 1.6.0
"@ | Set-Content (Join-Path $out 'Ruventium.FastestMon.yaml') -Encoding utf8

$installers = if ($DualScope) {
@"
Installers:
  - Architecture: x64
    Scope: user
    InstallerUrl: $url
    InstallerSha256: $sha
    ProductCode: '{A37814B1-0CF2-4D28-A74C-B9BA4652C6C9}_is1'
  - Architecture: x64
    Scope: machine
    InstallerUrl: $url
    InstallerSha256: $sha
    ProductCode: '{A37814B1-0CF2-4D28-A74C-B9BA4652C6C9}_is1'
"@
} else {
@"
Scope: user
Installers:
  - Architecture: x64
    InstallerUrl: $url
    InstallerSha256: $sha
    ProductCode: '{A37814B1-0CF2-4D28-A74C-B9BA4652C6C9}_is1'
"@
}

@"
PackageIdentifier: Ruventium.FastestMon
PackageVersion: $Version
Platform:
  - Windows.Desktop
MinimumOSVersion: 10.0.17763.0
InstallerType: inno
UpgradeBehavior: install
$installers
ManifestType: installer
ManifestVersion: 1.6.0
"@ | Set-Content (Join-Path $out 'Ruventium.FastestMon.installer.yaml') -Encoding utf8

$enPath = Join-Path $out 'Ruventium.FastestMon.locale.en-US.yaml'
(Get-Content $enPath -Raw) `
    -replace '(?m)^PackageVersion: .*', "PackageVersion: $Version" `
    -replace '(?m)^ReleaseNotesUrl: .*', "ReleaseNotesUrl: $notes" |
    Set-Content $enPath -Encoding utf8 -NoNewline

$ruPath = Join-Path $out 'Ruventium.FastestMon.locale.ru-RU.yaml'
(Get-Content $ruPath -Raw) `
    -replace '(?m)^PackageVersion: .*', "PackageVersion: $Version" `
    -replace '(?m)^ReleaseNotesUrl: .*', "ReleaseNotesUrl: $notes" |
    Set-Content $ruPath -Encoding utf8 -NoNewline

Write-Output "Generated Winget 1.6.0 manifests for v$Version in $out"

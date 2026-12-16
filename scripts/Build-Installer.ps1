[CmdletBinding()]
param([string] $Compiler)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'target/release/FastestMon.exe'
if (!(Test-Path -LiteralPath $exe)) {
    throw "Build the application first. Missing $exe"
}
$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1).Matches.Groups[1].Value
if (!$version) { throw 'Could not read the package version from Cargo.toml.' }
if (!$Compiler) { $Compiler = (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source }
if (!$Compiler) {
    $candidates = @(
        (Join-Path $env:LOCALAPPDATA 'Programs/Inno Setup 6/ISCC.exe'),
        (Join-Path $env:ProgramFiles 'Inno Setup 6/ISCC.exe')
    )
    $Compiler = $candidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
}
if (!$Compiler -or !(Test-Path -LiteralPath $Compiler)) {
    throw 'Inno Setup 6 compiler not found. Install it for the current user or pass -Compiler.'
}
& (Join-Path $root 'packaging/New-WizardBanner.ps1') -OutputFile (Join-Path $root 'target/wizard.bmp')
& $Compiler "/DAppVersion=$version" (Join-Path $root 'packaging/FastestMon.iss')
if ($LASTEXITCODE) { throw "Inno Setup failed with exit code $LASTEXITCODE" }
$output = Get-ChildItem -LiteralPath (Join-Path $root 'dist') -Filter "FastestMon-$version-windows-x64-setup.exe" |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (!$output) { throw 'Installer compiler returned success but produced no installer.' }
Get-FileHash -LiteralPath $output.FullName -Algorithm SHA256

# Source archives include only project inputs. Never ship user settings or local measurements.
param([string]$OutputDirectory, [switch]$IncludeDiagnostics)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = (Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"').Matches.Groups[1].Value
$dist = if ($OutputDirectory) { [IO.Path]::GetFullPath($OutputDirectory) } else { Join-Path $root 'dist' }
[void][IO.Directory]::CreateDirectory($dist)
$inputs = @(
    'third_party/plex/IBMPlexSans-Medium.ttf','third_party/plex/IBMPlexSans-SemiBold.ttf','third_party/plex/IBMPlexSans-Bold.ttf','third_party/plex/LICENSE.txt',
    'third_party/pawnio/IntelMSR.bin','third_party/pawnio/AMDFamily17.bin','third_party/pawnio/COPYING','third_party/pawnio/source.zip',
    '.github/workflows/ci.yml', '.github/workflows/pages.yml', '.github/ISSUE_TEMPLATE/bug_report.md', '.github/pull_request_template.md', '.github/dependabot.yml', '.gitignore', '.gitattributes', 'CONTRIBUTING.md', 'docs/ROADMAP.md', 'docs/FEATURE_MATRIX.md', 'SECURITY.md', 'Cargo.toml', 'build.rs', 'packaging/FastestMon.ico', 'packaging/icon.rs', 'packaging/FastestMon.png', 'Cargo.lock', 'LICENSE',
    'README.md','README.ru.md','docs/GUIDE.md','docs/TESTING.md','docs/RESULTS.md','docs/DEVELOPMENT.md','docs/index.html', 'THIRD-PARTY-NOTICES.txt', 'packaging/New-WizardBanner.ps1',
    'packaging/FastestMon.iss', 'packaging/winget/Ruventium.FastestMon.yaml', 'packaging/winget/Ruventium.FastestMon.installer.yaml', 'packaging/winget/Ruventium.FastestMon.locale.en-US.yaml', 'packaging/winget/Ruventium.FastestMon.locale.ru-RU.yaml',
    'scripts/Build-Installer.ps1', 'scripts/Package-Portable.ps1', 'scripts/Generate-WingetManifest.ps1',
    'scripts/Test-Distribution.ps1', 'scripts/Test-Docs.ps1', 'scripts/Test-Cpu.ps1', 'scripts/Prepare-PresentMon.ps1', 'scripts/Package-Source.ps1', 'scripts/Test-Panel.ps1','scripts/Test-Diagnostics.ps1', 'scripts/fixture.rs','examples/dxgi_probe.rs','scripts/Test-Dxgi.ps1','scripts/Test-Game.ps1','scripts/TraceLoss.ps1','scripts/Test-Release.ps1','scripts/Finalize-Release.ps1','CHANGELOG.md'
)
$inputs += Get-ChildItem (Join-Path $root 'src') -Filter '*.rs' -Recurse -File |
    ForEach-Object { $_.FullName.Substring($root.Length).TrimStart('\','/').Replace('\','/') }
$zip = Join-Path $dist "FastestMon-$version-source.zip"
$temp = Join-Path $dist "$([guid]::NewGuid()).tmp"
Add-Type -AssemblyName System.IO.Compression.FileSystem
try {
    $archive = [IO.Compression.ZipFile]::Open($temp, 'Create')
    try {
        foreach ($item in $inputs) {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, (Join-Path $root $item), $item)
        }
    } finally {
        $archive.Dispose()
    }
    if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip -Force }
    [IO.File]::Move($temp, $zip)
} finally {
    if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp }
}
$files = @($zip)
foreach ($suffix in 'windows-x64-portable.zip','windows-x64-setup.exe') {
    $file = Join-Path $dist "FastestMon-$version-$suffix"
    if (Test-Path -LiteralPath $file -PathType Leaf) { $files += $file }
}
if ($IncludeDiagnostics) {
    $diagnostics = Get-Item -LiteralPath "$root/target/release/FastestMon-Diagnostics.exe"
    if ($diagnostics.VersionInfo.ProductVersion -ne $version) { throw 'Wrong diagnostics version' }
    $files += (Copy-Item -LiteralPath $diagnostics.FullName -Destination $dist -Force -PassThru).FullName
}
$files | ForEach-Object { "$((Get-FileHash -LiteralPath $_ -Algorithm SHA256).Hash)  $([IO.Path]::GetFileName($_))" } |
    Set-Content (Join-Path $dist 'SHA256SUMS.txt') -Encoding ascii
Copy-Item (Join-Path $dist 'SHA256SUMS.txt') (Join-Path $dist "FastestMon-$version-SHA256SUMS.txt") -Force
Get-FileHash $zip -Algorithm SHA256

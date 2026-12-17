# Fetch the original, pinned Intel console only at build time. Never install it.
[CmdletBinding()]
param([string] $LocalFile)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$dir = [IO.Directory]::CreateDirectory((Join-Path $root '.artifacts'))
$name = 'PresentMon-2.6.1-x64.exe'
$hash = '809C339627136CB618B1C702A330045614D90BED42A9A4C74F0D817D8142845A'
$destination = Join-Path $dir.FullName $name
if ((Test-Path -LiteralPath $destination) -and (Get-FileHash -LiteralPath $destination).Hash -eq $hash) {
    Write-Output "Verified $name"
    return
}
$temp = Join-Path $dir.FullName "$([guid]::NewGuid()).exe"
try {
    if ($LocalFile) {
        Copy-Item -LiteralPath $LocalFile -Destination $temp
    } else {
        Invoke-WebRequest -Uri "https://github.com/GameTechDev/PresentMon/releases/download/v2.6.1/$name" -OutFile $temp
    }
    if ((Get-FileHash -LiteralPath $temp).Hash -ne $hash) { throw "Unexpected digest for $name" }
    if (Test-Path -LiteralPath $destination) { Remove-Item -LiteralPath $destination -Force }
    [IO.File]::Move($temp, $destination)
    Write-Output "Verified $name"
} finally {
    if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp }
}

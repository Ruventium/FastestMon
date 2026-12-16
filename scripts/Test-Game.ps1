# Exercise the visible overlay against an already running game.
param([string]$ProcessName = 'Megabonk', [ValidateRange(1,10)][int]$Cycles = 3)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$game = @(Get-Process -Name $ProcessName)
if ($game.Count -ne 1) { throw 'Specify one running game by process name.' }
$exe = (Resolve-Path (Join-Path $root 'target/release/FastestMon.exe')).Path
$report = Join-Path $root "target/game-$([guid]::NewGuid()).log"
if ($env:FASTESTMON_PRESENTMON) { throw 'Remove the custom console override before this test.' }
$options = "--smoke `"$report`" --pid $($game[0].Id) --cycles $Cycles --verify-switch --show-graph --require-frames"
$monitor = Start-Process -FilePath $exe -ArgumentList $options -Verb RunAs -PassThru
$monitor.WaitForExit()
Write-Output $report
$lines = Get-Content -LiteralPath $report
$lines | Select-Object -Last 5
# A handoff includes both detecting the stall and receiving the first batch.
# Report them separately so slow app startup isn't mistaken for a slow frame.
$lastAt = $null
$lastSource = $null
$launch = $null
foreach ($line in $lines) {
    if ($line -match '^console_start_ms=(\d+) ') {
        $launch = [long]$Matches[1]
    } elseif ($line -match '^at_ms=(\d+) source=(.+?) new_intervals=') {
        $at = [long]$Matches[1]
        $source = $Matches[2]
        if ($null -ne $lastAt -and $source -ne $lastSource) {
            $detail = ''
            if ($source -eq 'PresentMon' -and $null -ne $launch -and $launch -ge $lastAt) {
                $detail = " (detection $($launch-$lastAt) ms, startup $($at-$launch) ms)"
            }
            Write-Output "$lastSource -> $source  $($at-$lastAt) ms$detail"
        }
        $lastSource = $source
        $lastAt = $at
    }
}
if ($monitor.ExitCode -or $lines[-1] -notmatch 'result=OK$') { throw 'Game capture validation failed.' }
if ($game[0].HasExited) { throw 'Game closed during capture.' }

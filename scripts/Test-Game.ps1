# Exercise the visible overlay against an already running game.
param(
    [string]$ProcessName = 'Megabonk',
    [ValidateRange(1,10)][int]$Cycles = 3,
    [ValidateSet('Auto','Sdk','Both')][string]$Backup = 'Auto',
    [switch]$ViaService,
    [switch]$RequireDxgi,
    [switch]$VerifyDisplay,
    [switch]$RequireWarm,
    [switch]$TraceSdk
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$game = @(Get-Process -Name $ProcessName)
if ($game.Count -ne 1) { throw 'Specify one running game by process name.' }
$exe = (Resolve-Path (Join-Path $root 'target/release/FastestMon.exe')).Path
$report = Join-Path $root "target/game-$([guid]::NewGuid()).log"
if ($env:FASTESTMON_PRESENTMON) { throw 'Remove the custom console override before this test.' }
$total = if ($Backup -eq 'Both') { 2 * $Cycles } else { $Cycles }
if ($total -gt 10) { throw 'At most five cycles per provider in Both mode.' }
$options = "--smoke `"$report`" --pid $($game[0].Id) --cycles $total --verify-switch --show-graph --require-frames"
if ($TraceSdk) {
    if ($Backup -ne 'Sdk') { throw 'Use -Backup Sdk for SDK poll tracing.' }
    $RequireDxgi = $true
    $options += ' --trace-sdk'
}
if ($RequireWarm) {
    $VerifyDisplay = $true
    $RequireDxgi = $true
}
if ($VerifyDisplay) {
    if ($Backup -ne 'Sdk') { throw 'Use -Backup Sdk for the display tracker test.' }
    $options += ' --verify-display'
}
if ($Backup -eq 'Sdk') { $options += ' --sdk-from-cycle 1' }
if ($Backup -eq 'Both') { $options += " --sdk-from-cycle $($Cycles + 1)" }
$launch = @{ FilePath = $exe; ArgumentList = $options; PassThru = $true }
if ($ViaService) {
    $user = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
    if ($user.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'Run -ViaService from a non-elevated shell.'
    }
    if ((Get-Service FastestMonCapture -ErrorAction SilentlyContinue).Status -ne 'Running') {
        throw 'FastestMon Capture must be running.'
    }
    if ($Backup -eq 'Both') { throw 'Use -Backup Sdk or Auto for the service test.' }
} else {
    $launch.Verb = 'RunAs'
}
. "$PSScriptRoot/TraceLoss.ps1"
$before = Get-TraceLossSnapshot
$monitor = Start-Process @launch
if (!$monitor.WaitForExit(15000 * $total + 30000)) { throw 'Game capture timed out.' }
Write-Output $report
$lossReport = Compare-TraceLossSnapshot $before (Get-TraceLossSnapshot)
$lossReport | ConvertTo-Json | Set-Content -LiteralPath "$report.trace-loss.json"
Write-Output ($lossReport | ConvertTo-Json -Compress)
$lines = Get-Content -LiteralPath $report
$lines | Where-Object { $_ -match '^(focus_phase|etw_total_target_present|etw_lost_events|sdk_coverage|sdk_trace_polls|cycle_delivery|cycle|switch_counts|display_batches|clock_source|packets|samples|delivery_gap_ms)=' }
# A handoff includes both detecting the stall and receiving the first batch.
# Report them separately so slow app startup isn't mistaken for a slow frame.
$lastAt = $null
$lastSource = $null
$lastPhase = $null
$warmEntries = @{}
$launch = $null
foreach ($line in $lines) {
    if ($line -match '^console_start_ms=(\d+) ') {
        $launch = [long]$Matches[1]
    } elseif ($line -match '^at_ms=(\d+) source=(.+?) new_intervals=\d+ .* phase=(\d+)$') {
        $at = [long]$Matches[1]
        $source = $Matches[2]
        $phase = [int]$Matches[3]
        if ($RequireWarm -and $source -eq 'PresentMon SDK' -and $lastSource -eq 'DXGI ETW' -and
            $phase % 3 -eq 1 -and $lastPhase -eq ($phase - 1)) {
            $warmEntries[$phase] = 1 + [int]$warmEntries[$phase]
        }
        $lastPhase = $phase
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
if ($game[0].HasExited) { throw 'Game closed during capture.' }
if ($TraceSdk -and !($lines -match '^sdk_trace_polls=[1-9]\d* trace_drops=0$')) {
    throw 'Missing or incomplete SDK poll trace.'
}
if ($ViaService -and !($lines -match '^etw_total_target_present=.* broker=true broker_error=None ')) {
    throw 'Capture through FastestMon Capture was not confirmed.'
}
if ($RequireWarm) {
    # Display samples alone do not distinguish session reuse from a cold reopen.
    $stats = @($lines -match '^etw_total_target_present=')
    if ($stats.Count -ne 1 -or $stats[0] -notmatch ' sdk_sessions=1( |$)' -or
        $stats[0] -notmatch " sdk_warm_handoffs=$total( |$)") {
        throw "Expected one SDK session and $total warm handoffs."
    }
    for ($i = 0; $i -lt $total; $i++) {
        if ($warmEntries[3 * $i + 1] -ne 1) {
            throw "Missing DXGI ETW to SDK transition in cycle $($i + 1)."
        }
    }
}
if ($monitor.ExitCode -or $lines[-1] -notmatch 'result=OK$') { throw 'Game capture validation failed.' }
# A kernel-only title can normally pass without a DXGI reference. For a
# release comparison, require evidence from every cycle, not just result=OK.
if ($RequireDxgi) {
    if ($lines -match '^etw_total_target_present=.* sdk_gaps_500ms=[1-9]') {
        throw 'SDK returned late packets even though the visible graph passed.'
    }
    for ($cycle = 1; $cycle -le $total; $cycle++) {
        if (@($lines -match "^cycle=$cycle dxgi_comparison=pass ").Count -ne 1) {
            throw "Missing passing DXGI comparison in cycle $cycle"
        }
    }
}
if ($lines -match '^etw_total_target_present=.* sdk_queue_drops=[1-9]') {
    throw 'SDK queue dropped intervals during capture.'
}
if ($VerifyDisplay) {
    $evidence = @($lines -match '^display_batches=\[[0-9, ]+\]$')
    if ($evidence.Count -ne 1) { throw 'Missing display tracker evidence.' }
    $batches = [regex]::Matches($evidence[0], '\d+')
    if ($batches.Count -ne 3 * $total) { throw 'Incomplete display tracker evidence.' }
    foreach ($batch in $batches) {
        if ([int]$batch.Value -lt 3) { throw 'Too few display tracker batches.' }
    }
}
if ($Backup -ne 'Auto') {
    for ($i = 0; $i -lt $total; $i++) {
        $phase = 3 * $i + 1
        $source = if ($Backup -eq 'Both' -and $i -lt $Cycles) { 'PresentMon' } else { 'PresentMon SDK' }
        $pattern = "^at_ms=\d+ source=$source new_intervals=.+ phase=$phase$"
        if (@($lines -match $pattern).Count -lt 3) { throw "Missing $source frames in phase $phase" }
    }
}

# Run with a prebuilt binary and a separate D3D11 workload. No synthetic CSV input.
param([ValidateRange(1,4)][int]$SyncInterval = 1, [switch]$Elevated, [switch]$VerifySwitch, [switch]$Foreground)
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/TraceLoss.ps1"
$root = Split-Path -Parent $PSScriptRoot
$probe = Join-Path $root 'target/release/examples/dxgi_probe.exe'
$exe = Join-Path $root 'target/release/FastestMon.exe'
if (!(Test-Path $probe) -or !(Test-Path $exe)) {
    throw 'Build first with cargo build --release --locked --bin FastestMon --example dxgi_probe'
}
if ($env:FASTESTMON_PRESENTMON) { throw 'Use a clean environment without a custom PresentMon path for this test.' }
$dir = New-Item -ItemType Directory -Path (Join-Path $root "target/dxgi-$([guid]::NewGuid())")
$seconds = if ($VerifySwitch) { 15 } else { 7 }
$gate = Join-Path $dir.FullName 'go.flag'
$before = Get-TraceLossSnapshot
if ($Foreground -and !$VerifySwitch) { throw '-Foreground needs -VerifySwitch for focus evidence.' }
$focus = if ($Foreground) { ' --foreground' } else { '' }
$generator = Start-Process -FilePath $probe -ArgumentList "$SyncInterval $($seconds+3) `"$gate`"$focus" -WindowStyle Hidden -PassThru -RedirectStandardOutput "$dir/workload.log"
$launch = @{FilePath=$exe; WorkingDirectory=$dir.FullName; WindowStyle='Hidden'; PassThru=$true}
if ($Elevated) { $launch.Verb = 'RunAs' }
$options = "--smoke `"$dir/monitor.log`" --pid $($generator.Id) --seconds $seconds --require-frames"
if ($VerifySwitch) { $options += ' --verify-switch --show-graph' }
try {
    $monitor = Start-Process @launch -ArgumentList $options
    [IO.File]::WriteAllText($gate,'')
} catch {
    if (!$generator.HasExited) { $generator.Kill() }
    throw
}
if (!$monitor.WaitForExit(25000)) { throw 'Monitor timed out' }
if (!$generator.WaitForExit(6000)) { throw 'D3D11 probe timed out' }
Write-Output "Test logs in $dir"
$lossReport = Compare-TraceLossSnapshot $before (Get-TraceLossSnapshot)
$lossReport | ConvertTo-Json | Set-Content -LiteralPath "$dir/trace-loss.json"
Write-Output ($lossReport | ConvertTo-Json -Compress)
$reference = Get-Content "$dir/workload.log" -Raw
$stats = Get-Content "$dir/monitor.log" -Tail 1
Write-Output $reference
$phases = @(Get-Content "$dir/monitor.log" | Where-Object { $_ -match '^focus_phase=' })
$phases
if ($Foreground) {
    if ($phases.Count -ne 3 -or $phases[0] -notmatch '^focus_phase=0 foreground=[1-9]' -or
        $phases[1] -notmatch '^focus_phase=1 foreground=[1-9][0-9]* background=0 unknown=0$' -or
        $phases[2] -notmatch '^focus_phase=2 foreground=[1-9][0-9]* background=0 unknown=0$') {
        throw "Foreground not confirmed. Click the probe during the first three seconds and keep it active. See $dir/monitor.log"
    }
}
$evidence = Get-Content "$dir/monitor.log" | Where-Object { $_ -match '^(clock_source|cycle|cycle_delivery|packets|switch_counts|etw_total_target_present|etw_lost_events)=' }
$evidence
Write-Output $stats
if ($generator.ExitCode -or $reference -notmatch 'fps=([0-9.]+)') { throw 'The D3D11 workload failed.' }
$fps = [double]$Matches[1]
if ($monitor.ExitCode -or $stats -notmatch 'result=OK$') {
    $delivery = $evidence | Where-Object { $_ -match '^cycle_delivery=.* gaps_500ms=[1-9]' }
    if ($delivery) { throw "Frame delivery stalled. $delivery. See $dir/monitor.log" }
    throw "Capture verification failed. $stats. See $dir/monitor.log"
}
if ($stats -notmatch 'intervals=(\d+) .*avg_fps=([0-9.]+)') { throw 'Missing frame statistics in monitor.log.' }
$count = [int]$Matches[1]
$measured = [double]$Matches[2]
# Different startup times can affect pacer averages. Reject partial or unrelated streams.
if ($fps -le 0 -or $count -lt $fps*3 -or [math]::Abs($fps-$measured)/$fps -gt 0.15) {
    throw 'Probe and capture disagree by over 15 percent or too few intervals were received.'
}
if ($VerifySwitch) {
    $switch = @($evidence | Where-Object {$_ -match '^switch_counts='})
    if ($switch.Count -ne 1 -or $switch[0] -notmatch 'batches=\[(\d+), (\d+), (\d+)\] empty_graph=0$') { throw 'Missing graph evidence' }
    foreach ($index in 1,2,3) {
        if ([int]$Matches[$index] -lt 3) { throw "Insufficient live graph updates in phase $index" }
    }
    'Visible graph verified across both source changes.'
}
Write-Output 'Live DXGI comparison passed.'

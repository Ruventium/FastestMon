# Run with a prebuilt binary and a separate D3D11 workload. No synthetic CSV input.
param([ValidateRange(1,4)][int]$SyncInterval = 1, [switch]$Elevated, [switch]$VerifySwitch)
$ErrorActionPreference = 'Stop'
function Get-TraceLossSnapshot {
    $snapshot = @{}
    try {
        foreach ($row in (Get-CimInstance Win32_PerfFormattedData_Counters_EventTracingforWindowsSession -OperationTimeoutSec 3 -ErrorAction Stop)) {
            if ($row.Name -and $row.Name -notlike 'FastestMon*' -and $row.Name -ne '_Total' -and $null -ne $row.EventsLost) {
                $snapshot[$row.Name] = [long]$row.EventsLost
            }
        }
    } catch { return @{} }
    return $snapshot
}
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
$generator = Start-Process -FilePath $probe -ArgumentList "$SyncInterval $($seconds+3) `"$gate`"" -WindowStyle Hidden -PassThru -RedirectStandardOutput "$dir/workload.log"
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
# Compare existing counters only. Never export names of other applications.
$after = Get-TraceLossSnapshot
$deltas = @{}
foreach ($name in $before.Keys) {
    if ($after.ContainsKey($name) -and $after[$name] -ge $before[$name]) {
        $deltas[$name] = $after[$name] - $before[$name]
    }
}
$lossReport = [ordered]@{
    comparable_sessions = $deltas.Count
    sessions_with_new_losses = if ($deltas.Count) { @($deltas.Values | Where-Object { $_ -gt 0 }).Count }
    dca_pmon_delta = $deltas['DCA_PMON']
    pmservice_delta = $deltas['PMService']
}
$lossReport | ConvertTo-Json | Set-Content -LiteralPath "$dir/trace-loss.json"
Write-Output ($lossReport | ConvertTo-Json -Compress)
$reference = Get-Content "$dir/workload.log" -Raw
$stats = Get-Content "$dir/monitor.log" -Tail 1
Write-Output $reference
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

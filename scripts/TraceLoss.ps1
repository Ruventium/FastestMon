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

function Compare-TraceLossSnapshot([hashtable]$Before, [hashtable]$After) {
    # Compare existing counters only. Never export names of other applications.
    $deltas = @{}
    foreach ($name in $before.Keys) {
        if ($after.ContainsKey($name) -and $after[$name] -ge $before[$name]) {
            $deltas[$name] = $after[$name] - $before[$name]
        }
    }
    return [ordered]@{
        comparable_sessions = $deltas.Count
        sessions_with_new_losses = if ($deltas.Count) { @($deltas.Values | Where-Object { $_ -gt 0 }).Count }
        dca_pmon_delta = $deltas['DCA_PMON']
        pmservice_delta = $deltas['PMService']
    }
}

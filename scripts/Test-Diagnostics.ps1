# Exercise an isolated copy. Never attach to an existing user session.
param([switch]$Standalone,[switch]$RequireFrames,[ValidateSet('Auto','English','Russian')][string]$Interface='Auto')
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$dir=New-Item -ItemType Directory -Path "$root/target/Тест диагностики $([guid]::NewGuid())"
$name=if($Standalone){'FastestMon-Diagnostics'}else{'FastestMon'}
$exe=(Copy-Item "$root/target/release/$name.exe" -Destination $dir -PassThru).FullName
New-Item -ItemType File "$dir/portable.flag" | Out-Null
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public class DiagnosticTest {
[DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h,int msg,int w,int l);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Rect rect);
public struct Rect{ public int left,top,right,bottom; }
}
"@
function Wait-TestWindow($proc){
    for($i=0;$i -lt 60;$i++){
        $proc.Refresh()
        if($proc.MainWindowHandle -ne [IntPtr]::Zero){return $proc.MainWindowHandle}
        Start-Sleep -Milliseconds 100
    }
    throw 'No window'
}
$panel=$null
$check=$null
try{
    if($Standalone){
        $language=switch($Interface){'Russian'{'ru'} 'English'{'en'} default{'auto'}}
        $check=Start-Process $exe -ArgumentList "--diagnostics --lang $language --theme paper" -PassThru
    }
    else{
        $panel=Start-Process $exe -ArgumentList '--settings' -PassThru
        $h=Wait-TestWindow $panel
        Start-Sleep -Milliseconds 350
        $rect=New-Object DiagnosticTest+Rect
        [void][DiagnosticTest]::GetWindowRect($h,[ref]$rect)
        # Diagnostics is in the sidebar, including the compact icon-only layout.
        $scale=($rect.bottom-$rect.top)/646
        $x=[int](32*$scale)
        $y=[int](460*$scale)
        [void][DiagnosticTest]::PostMessageW($h,513,1,$x+65536*$y)
        for($i=0;$i -lt 60;$i++){
            $check=Get-Process -Name $name -ErrorAction SilentlyContinue | Where-Object {$_.Id -ne $panel.Id -and $_.Path -eq $exe} | Select-Object -First 1
            if($check){break}
            Start-Sleep -Milliseconds 100
        }
        if(!$check){throw 'Diagnostics did not open from the menu'}
    }
    $h=Wait-TestWindow $check
    [void][DiagnosticTest]::PostMessageW($h,256,13,0)
    for($i=0;$i -lt 45;$i++){
        Start-Sleep -Seconds 1
        $zip=Get-ChildItem $dir.FullName -Filter '*.zip'
        if($zip){break}
    }
    if(!$zip){throw 'No ZIP'}
    Expand-Archive -LiteralPath $zip.FullName -DestinationPath "$dir/out"
    $files=(Get-ChildItem "$dir/out" -File -Recurse).Name | Sort-Object
    if(($files -join ',') -ne 'report.json,summary.txt'){throw 'Unexpected files'}
    $raw=Get-Content "$dir/out/report.json" -Raw
    if($raw -match '([A-Za-z]:\\|\.exe|"pid"|"(path|username)")'){throw 'Unexpected field'}
    $data=$raw | ConvertFrom-Json
    if(!$data.hardware.ram_bytes -or !$data.frames.presentations -or $data.version -ne (Get-Item $exe).VersionInfo.ProductVersion){throw "Incomplete report $($data.status)"}
    if ($data.elevated -isnot [bool]) {throw 'Missing elevation state'}
    if (!$data.hardware.PSObject.Properties['wddm_resident_non_aperture_bytes']) {throw 'Missing WDDM cross-check field'}
    if (!$data.frames.display.state) {throw 'Missing display state'}
    if ($data.frames.phase_batches.Count -ne 3 -or !$data.frames.presentmon.PSObject.Properties['console_launches']){throw 'Missing frame delivery diagnostics'}
    foreach ($field in 'to_backup_ms','within_backup_ms','to_primary_ms') {
        if (!$data.frames.PSObject.Properties[$field]) { throw "Missing delivery metric: $field" }
        $ms = $data.frames.$field
        if ($null -ne $ms) {
            $limit = if ($field -eq 'within_backup_ms') { $data.frames.normal_gap_ms } else { $data.frames.transition_gap_ms }
            if (!$data.frames.etw_pause_test -or $ms -lt 0 -or $ms -gt $limit) { throw "Inconsistent delivery metric: $field" }
        }
    }
    if($Standalone -and $Interface -ne 'Auto'){
        $summary=Get-Content "$dir/out/summary.txt" -Raw -Encoding UTF8
        if($Interface -eq 'English' -and $summary -notmatch 'Reference FPS') {throw 'Expected English summary'}
        if($Interface -eq 'Russian' -and $summary -notmatch '\u041A\u043E\u043D\u0442\u0440\u043E\u043B\u044C\u043D\u044B\u0439 FPS') {throw 'Expected Russian summary'}
    }
    foreach ($record in $data.hardware.desktop_compositors) {
        if ($null -ne $data.hardware.vram_used_bytes -and $null -ne $record.dedicated_bytes -and $record.above_adapter_total -ne ($record.dedicated_bytes -gt $data.hardware.vram_used_bytes)) {throw 'Inconsistent DWM warning'}
    }
    if(!$data.hardware.pawnio){throw 'No PawnIO status'}
    if($data.hardware.pawnio -eq 'access_denied' -and ($null -ne $data.hardware.cpu_c -or $null -ne $data.hardware.cpu_w)){throw 'Access failure must not yield fake readings'}
    if (-not $data.hardware.backends.igcl -or -not $data.hardware.backends.nvml) { throw 'Missing GPU backend status' }
    if ($data.hardware.sample_count -lt 1) { throw 'Missing sampler telemetry count' }
    if ($data.checks.overall -notin @('pass','warn','fail','partial')) { throw "Unexpected checks overall: $($data.checks.overall)" }
    if ($data.load_test.status -ne 'ok' -or $data.load_test.gpu -ne $data.hardware.gpu) {throw 'Load process failed or used a different adapter'}
    if ($data.load_test.samples -lt 1) { throw 'Missing 4s load test samples' }
    if ($data.checks.load_test.status -notin @('pass','warn')) { throw "Unexpected load_test status: $($data.checks.load_test.status)" }
    if (-not $data.system.displays -or $data.system.displays.Count -lt 1) { throw 'Missing display topology' }
    foreach ($disp in $data.system.displays) {
        if ($disp.overlay_fit -isnot [bool]) { throw 'Missing display overlay_fit' }
    }
    if(Test-Path "$dir/profiles.json"){throw 'Unexpected profile write'}
    $data.frames
    if (!$data.status) { throw 'Missing measurement verdict' }
    if ($data.status -ne 'ok') {
        if ($RequireFrames) { throw "Frame measurement failed: $($data.status)" }
        Write-Warning "Report generated but frame measurement failed: $($data.status). Check hardware results before release."
    }
    $data.status
}finally{
    foreach($p in $check,$panel){
        if ($p -and !$p.HasExited) {
            if ($p -eq $panel) {
                [void][DiagnosticTest]::PostMessageW($p.MainWindowHandle,0x8034,103,0)
            } else {
                [void]$p.CloseMainWindow()
            }
            if (!$p.WaitForExit(3000)) {$p.Kill()}
        }
    }
}

# Exercise a fresh portable copy. Only its own window receives messages.
param([switch]$LocalBuild, [switch]$WithMenu, [switch]$LaunchOnly)
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
$ErrorActionPreference='Stop'
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class PanelCheck {
[DllImport("user32.dll", SetLastError=true)] public static extern bool RegisterHotKey(IntPtr h,int id,uint modifiers,uint key);
[DllImport("user32.dll")] public static extern bool UnregisterHotKey(IntPtr h,int id);
[DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr h,int msg,int w,int l);
[DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
[DllImport("user32.dll")] public static extern int GetWindowLongW(IntPtr h,int index);
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Rect rect);
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowExW(IntPtr parent, IntPtr after, string cls, string title);
[DllImport("user32.dll")] public static extern int GetWindowThreadProcessId(IntPtr h, out int pid);
[DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr value);
[DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,int flags);
public static IntPtr FindOwned(string cls,int pid){
    IntPtr h=IntPtr.Zero;
    int id;
    while((h=FindWindowExW(IntPtr.Zero,h,cls,null))!=IntPtr.Zero) {
        if(GetWindowThreadProcessId(h,out id)!=0 && id==pid) return h;
    }
    return IntPtr.Zero;
}
public struct Rect{ public int left,top,right,bottom; }
}
"@
$dir=New-Item -ItemType Directory -Path "target/ui-$([guid]::NewGuid())"
$version=(Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"').Matches.Groups[1].Value
if($LocalBuild) {
    Copy-Item -LiteralPath "target/release/FastestMon.exe" -Destination $dir.FullName
    New-Item -Path "$dir/portable.flag" -ItemType File | Out-Null
} else {
    Expand-Archive -LiteralPath "dist/FastestMon-$version-windows-x64-portable.zip" -DestinationPath $dir.FullName
}
# The settings sidebar collapses at smaller widths. Derive the logical
# body origin from the rendered height so the same clicks work at any DPI.
function Get-PanelX([int]$XPosition, $Rect) {
    $scale=($Rect.bottom-$Rect.top)/646
    $width=[int](($Rect.right-$Rect.left)/$scale)
    $nav=if ($width -ge 1120 -or ($width -ge 832 -and $width -lt 976)) {192} else {64}
    $left=if ($width -ge 976) {$nav} else {[int](($width+$nav-640)/2)}
    if ($XPosition -lt 0) {return [int](32*$scale)}
    return [int](($left+$XPosition)*$scale)
}
function Test-SettingsVisible([IntPtr] $Window) {
    # The overlay shares the HWND but has WS_EX_NOACTIVATE.
    [PanelCheck]::IsWindowVisible($Window) -and !([PanelCheck]::GetWindowLongW($Window,-20) -band 0x08000000)
}
function Close-AppliedSettings([IntPtr] $Window) {
    if (!(Test-SettingsVisible $Window)) {throw 'Apply dismissed the settings panel'}
    [void][PanelCheck]::PostMessageW($Window,256,27,0)
    Start-Sleep -Milliseconds 250
    if (Test-SettingsVisible $Window) {throw 'Escape did not close the settings panel'}
}

# A separate configuration keeps this scenario independent of global hotkeys.
$probe=New-Item -ItemType Directory -Path "$dir/launch"
Copy-Item "$dir/FastestMon.exe","$dir/portable.flag" -Destination $probe.FullName
$exe="$probe/FastestMon.exe"
foreach ($launch in '--startup --scheduled','--settings') {
    $app=Start-Process $exe -ArgumentList $launch -PassThru
    $panel=[IntPtr]::Zero
    try {
        for($try=0;$try -lt 50 -and ($panel -eq [IntPtr]::Zero);$try++) {
            Start-Sleep -Milliseconds 100
            $panel=[PanelCheck]::FindOwned("FastestMon-panel",$app.Id)
        }
        if (($panel -eq [IntPtr]::Zero)) {throw 'Missing launch probe window'}
        Start-Sleep -Milliseconds 500
        if ($launch -eq '--settings') {
            $restored=New-Object PanelCheck+Rect
            [void][PanelCheck]::GetWindowRect($panel,[ref]$restored)
            if (!(Test-SettingsVisible $panel) -or ($restored.right-$restored.left) -ne $newWidth) {throw 'Saved panel width did not survive restart'}
            $height=$restored.bottom-$restored.top
            $closePoint=(Get-PanelX 100 $restored)+65536*[int](608*$height/646)
            foreach ($method in 'To tray','Save and close','Alt+F4','WM_CLOSE') {
                switch ($method) {
                    'To tray' {[void][PanelCheck]::PostMessageW($panel,513,1,$closePoint)}
                    'Save and close' {
                        [void][PanelCheck]::PostMessageW($panel,513,1,(Get-PanelX 290 $restored)+65536*[int](224*$height/646))
                        [void][PanelCheck]::PostMessageW($panel,513,1,$closePoint)
                    }
                    'Alt+F4' {[void][PanelCheck]::PostMessageW($panel,0x112,0xf060,0)}
                    'WM_CLOSE' {[void][PanelCheck]::PostMessageW($panel,16,0,0)}
                }
                Start-Sleep -Milliseconds 500
                if ($app.HasExited -or (Test-SettingsVisible $panel)) {throw "$method did not return to tray"}
                if ($method -eq 'Save and close' -and !(Get-Content "$probe/profiles.json" -Raw | ConvertFrom-Json).layouts[0].extra.hide_avg) {throw 'Save and close lost AVG change'}
                # Reopen through the tray command on the original process.
                [void][PanelCheck]::PostMessageW($panel,0x8034,101,0)
                Start-Sleep -Milliseconds 500
                if ($app.HasExited -or !(Test-SettingsVisible $panel)) {throw "Cannot reopen settings after $method"}
            }
            continue
        }
        if (Test-SettingsVisible $panel) {throw 'Scheduled launch opened settings'}
        foreach ($arg in '--startup','--startup --scheduled','--settings') {
            $second=Start-Process $exe -ArgumentList $arg -PassThru
            if (!$second.WaitForExit(3000)) {Stop-Process -InputObject $second; throw 'Duplicate launch did not exit'}
            Start-Sleep -Milliseconds 650
            if ($second.ExitCode -or (Test-SettingsVisible $panel) -ne ($arg -eq '--settings')) {throw "Unexpected panel on relaunch $arg"}
        }
        $r=New-Object PanelCheck+Rect
        [void][PanelCheck]::GetWindowRect($panel,[ref]$r)
        $w=$r.right-$r.left
        $height=$r.bottom-$r.top
        [void][PanelCheck]::PostMessageW($panel,513,1,($w-4)+65536*($height-4))
        [void][PanelCheck]::PostMessageW($panel,512,1,($w-84)+65536*($height-54))
        [void][PanelCheck]::PostMessageW($panel,514,0,($w-84)+65536*($height-54))
        Start-Sleep -Milliseconds 350
        [void][PanelCheck]::GetWindowRect($panel,[ref]$r)
        $newWidth=$r.right-$r.left
        $newHeight=$r.bottom-$r.top
        if ($newWidth -ge $w -or $newHeight -ge $height -or $newHeight -lt $height*0.75) {throw "Resize failed $w x $height to $newWidth x $newHeight"}
        $avgPoint=(Get-PanelX 290 $r)+65536*[int](224*$newHeight/646)
        # Navigate to Overview and back, then toggle both low counters twice.
        foreach($pt in @(@(-1,78),@(-1,118),@(100,500),@(300,500),@(100,500),@(300,500))){
            $xx=Get-PanelX $pt[0] $r
            [void][PanelCheck]::PostMessageW($panel,513,1,$xx+65536*[int]($pt[1]*$newHeight/646))
        }
        [void][PanelCheck]::PostMessageW($panel,513,1,$avgPoint)
        [void][PanelCheck]::PostMessageW($panel,256,13,0)
        Start-Sleep -Milliseconds 400
        if (!(Test-SettingsVisible $panel)) {throw 'Enter dismissed settings'}
        [void][PanelCheck]::PostMessageW($panel,513,1,$avgPoint)
        Close-AppliedSettings $panel
        $saved=Get-Content "$probe/profiles.json" -Raw | ConvertFrom-Json
        $game=$saved.layouts[0]
        if (!$saved.panel_width -or !$game.lows -or $game.extra.hide_avg -or !$game.extra.hide_one -or !$game.extra.hide_tenth) {throw 'AVG or size lost after Apply, edit and Escape'}
    } finally {
        if ($panel -ne [IntPtr]::Zero) {[void][PanelCheck]::PostMessageW($panel,0x8034,103,0)}
        if (!$app.WaitForExit(3000)) {Stop-Process -InputObject $app; throw 'Launch probe did not close'}
    }
}
'Silent scheduled and duplicate launch, interactive relaunch, resize, AVG, Enter, Escape, saved size, tray close, save and close, Alt+F4, reopen and quit OK'
if ($LaunchOnly) {return}

rustc scripts/fixture.rs -o "$dir/fixture.exe"
if($LASTEXITCODE){throw 'Could not build CSV fixture'}
$isElevated=([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
$previousPath=$env:FASTESTMON_PRESENTMON
try {
    $env:FASTESTMON_PRESENTMON="$dir/fixture.exe"
    $p=Start-Process -FilePath "$dir/FastestMon.exe" -ArgumentList "--settings --pid $PID" -PassThru
} finally {
    $env:FASTESTMON_PRESENTMON=$previousPath
}
try{
Start-Sleep -Milliseconds 750
$p.Refresh()
$h=$p.MainWindowHandle
if($h -eq [IntPtr]::Zero){throw 'missing panel'}
$r=New-Object PanelCheck+Rect
[void][PanelCheck]::GetWindowRect($h,[ref]$r)
$x=Get-PanelX 520 $r
$y=[int](72*($r.bottom-$r.top)/646)
[void][PanelCheck]::PostMessageW($h,513,1,$x+65536*$y)
Start-Sleep -Milliseconds 120
$timingX=Get-PanelX 208 $r
foreach($line in 138,194) {
    $timingY=[int]($line*($r.bottom-$r.top)/646)
    [void][PanelCheck]::PostMessageW($h,513,1,$timingX+65536*$timingY)
}
# Open the second page, change only this profile and apply via Alt+F7.
foreach($pt in @(@(-1,160),@(72,120),@(72,296),@(360,120),@(310,518),@(482,562),@(110,562),@(-1,200),@(270,190),@(550,320),@(510,400),@(270,535),@(390,530),@(488,117),@(488,437),@(90,539))){
    $ax=Get-PanelX $pt[0] $r
    $ay=[int]($pt[1]*($r.bottom-$r.top)/646)
    [void][PanelCheck]::PostMessageW($h,513,1,$ax+65536*$ay)
}
# Enter the block editor and drag the graph below GPU and VRAM.
foreach ($event in @(@(513,1,420,569),@(513,1,82,156),@(512,1,82,262),@(514,0,82,262),@(513,1,80,534))) {
    $ax=Get-PanelX $event[2] $r
    $ay=[int]($event[3]*($r.bottom-$r.top)/646)
    [void][PanelCheck]::PostMessageW($h,$event[0],$event[1],$ax+65536*$ay)
}
Start-Sleep -Milliseconds 150
if(Test-Path "$dir/profiles.json"){throw 'Draft was saved too early'}
$editing=$true
foreach($expected in 2,0,1,2){
[void][PanelCheck]::PostMessageW($h,786,1,0)
# PostMessage returns before the UI handles the key and commits the profile.
# Send each press only once, then wait for the actual persisted transition.
$deadline = [Diagnostics.Stopwatch]::StartNew()
do {
    Start-Sleep -Milliseconds 50
    if ($p.HasExited) { throw "Panel exited before saving profile $expected" }
    $got = $null
    if (Test-Path -LiteralPath "$dir/profiles.json") {
        $got = (Get-Content -Raw -LiteralPath "$dir/profiles.json" | ConvertFrom-Json).current
    }
} until ($got -eq $expected -or $deadline.ElapsedMilliseconds -ge 3000)
if ($got -ne $expected) { throw "profile $got expected $expected" }
if ($editing) {
    Close-AppliedSettings $h
    $editing=$false
}
"Profile $got OK"
}
$layouts=(Get-Content -Raw "$dir/profiles.json" | ConvertFrom-Json).layouts
if($layouts[2].readout_ms -ne 500 -or $layouts[2].graph_seconds -ne 6 -or $layouts[0].readout_ms -ne 300 -or $layouts[0].graph_seconds -ne 3){throw 'Timing leaked across profiles'}
if($layouts[2].extra.driver -ne 1 -or !$layouts[2].extra.ram_speed -or $layouts[0].extra.driver -ne 0){throw "GPU and RAM settings were not isolated"}
if(!$layouts[2].extra.clock -or $layouts[2].extra.stutter_ms -ne 25 -or $layouts[2].extra.gpu_rows -ne 1 -or $layouts[0].extra.clock -or $layouts[1].extra.gpu_rows){throw 'Advanced settings leaked across profiles'}
if(!$layouts[2].extra.sensor_fields.gpu_hotspot -or $layouts[2].extra.overlay_width -ne 340 -or $layouts[2].extra.section_colors[1] -ne 1 -or !$layouts[2].extra.input_latency -or $layouts[0].extra.sensor_fields.gpu_hotspot -or $layouts[0].extra.overlay_width -ne 0 -or $layouts[0].extra.input_latency){throw 'Sensor and appearance settings leaked across profiles'}
if($layouts[2].extra.sensor_fields.order[0] -ne 2 -or $layouts[2].extra.sensor_fields.order[10] -ne 11 -or $layouts[0].extra.sensor_fields.order[0] -ne 0){throw 'Sensor order was not isolated'}
if(($layouts[2].extra.blocks -join ',') -ne 'gpu,vram,graph,video_apps,cpu,ram,ram_apps' -or $null -ne $layouts[0].extra.blocks){throw 'Block drag did not persist in the active profile'}
"Block drag, individual sensors, order, latency and profile appearance applied"

if($layouts[2].extra.cpu_sensors -ne $false -or $null -ne $layouts[0].extra.cpu_sensors){throw 'CPU sensor preference leaked across profiles'}
'Advanced controls and Alt+F7 verified'
'Display timing applied only to the selected profile'
foreach($expected in $false,$true){
[void][PanelCheck]::PostMessageW($h,786,2,0)
Start-Sleep -Milliseconds 160
if([PanelCheck]::IsWindowVisible($h) -ne $expected){throw 'visibility'}
"Visibility $expected OK"
}
[void][PanelCheck]::PostMessageW($h,786,5,0)
for($i=0;$i -lt 30 -and !(Test-Path "$dir/benchmarks/*.csv");$i++){Start-Sleep -Milliseconds 100}
if($isElevated) {
    # Never execute an environment-selected provider with administrator rights.
    # Exercise the real recording start/stop paths on elevated Windows runners.
    if($WithMenu) { throw 'For the replay-under-menu test use a standard session.' }
    if (!(Test-Path "$dir/benchmarks/*.csv")) {throw 'Recording did not start'}
    [void][PanelCheck]::PostMessageW($h,786,5,0)
    Start-Sleep -Milliseconds 400
    if (!(Test-Path "$dir/benchmarks/*.txt")) {throw 'Recording did not finish'}
    'Verified CSV lifecycle without the unelevated test provider'
} else {
    if($WithMenu) {
        [void][PanelCheck]::PostMessageW($h,32819,1,517)
        for($i=0;$i -lt 40;$i++){
            Start-Sleep -Milliseconds 50
            $popup=[PanelCheck]::FindOwned("FastestMon-popup",$p.Id)
            $menu=[PanelCheck]::FindOwned("#32768",$p.Id)
            if ($popup -and $menu -and [PanelCheck]::IsWindowVisible($menu)){break}
        }
        if (!$menu -or !$popup -or ![PanelCheck]::IsWindowVisible($menu)) {throw "Missing native tray popup"}
        Start-Sleep -Milliseconds 250
        Add-Type -AssemblyName System.Drawing
        $bounds=New-Object PanelCheck+Rect
        $oldDpi=[PanelCheck]::SetThreadDpiAwarenessContext([IntPtr](-4))
        try { [void][PanelCheck]::GetWindowRect($menu,[ref]$bounds) }
        finally { if($oldDpi) {[void][PanelCheck]::SetThreadDpiAwarenessContext($oldDpi)} }
        $bitmap=[Drawing.Bitmap]::new(($bounds.right-$bounds.left),($bounds.bottom-$bounds.top))
        $graphics=[Drawing.Graphics]::FromImage($bitmap)
        $dc=$graphics.GetHdc()
        try { $printed=[PanelCheck]::PrintWindow($menu,$dc,2) }
        finally { $graphics.ReleaseHdc($dc); $graphics.Dispose() }
        try { if ($printed) { $bitmap.Save("$dir/tray.png",[Drawing.Imaging.ImageFormat]::Png) } }
        finally { $bitmap.Dispose() }
        "Native popup in $dir"
    }
    New-Item -ItemType File -Path "$dir/emit.flag" | Out-Null
    for($i=0;$i -lt 60;$i++){
        Start-Sleep -Milliseconds 100
        $rows=@(Import-Csv "$dir/benchmarks/*.csv")
        if($rows.Count -ge 1001){break}
    }
    if($WithMenu){
        $stillOpen=[PanelCheck]::IsWindowVisible($menu)
        [void][PanelCheck]::PostMessageW($popup,16,0,0)
        if(!$stillOpen -or $rows.Count -ne 1001) {throw "Expected 1001 samples while popup visible, got $($rows.Count) (visible=$stillOpen)"}
        "Received $($rows.Count) intervals while the native menu was open"
        Start-Sleep -Milliseconds 200
        if([PanelCheck]::IsWindowVisible($menu)) {throw 'Menu did not close'}
    }
    [void][PanelCheck]::PostMessageW($h,786,5,0)
    Start-Sleep -Milliseconds 300
    $rows=@(Import-Csv "$dir/benchmarks/*.csv")
    if($rows.Count -ne 1001){throw "Expected 1001 samples, got $($rows.Count)"}
    for($i=0;$i -lt $rows.Count;$i++){
        $row=$rows[$i]
        $ms=if($i -eq 1000){32.0}else{8.25}
        if([int]$row.frame -ne $i+1 -or [double]$row.frame_ms -ne $ms -or $row.source -ne 'PresentMon' -or [int]$row.pid -ne $PID){throw "Incorrect CSV row $i"}
    }
    $report=Get-Content -Raw -Encoding UTF8 "$dir/benchmarks/*.txt"
    if ($report -notmatch 'Batches|\u041F\u0430\u043A\u0435\u0442\u043E\u0432 \u0434\u0430\u043D\u043D\u044B\u0445' -or $report -notmatch 'Longest delivery gap|\u041C\u0430\u043A\u0441\u0438\u043C\u0430\u043B\u044C\u043D\u0430\u044F \u043F\u0430\u0443\u0437\u0430 \u043C\u0435\u0436\u0434\u0443 \u043F\u0430\u043A\u0435\u0442\u0430\u043C\u0438' -or $report -notmatch '1001' -or $report -notmatch '32\.000' -or $report -notmatch '0[,.]1% Low \u2014 49\.69 FPS') { throw "Unexpected report $report" }
    'CSV and summary verified for 1001 intervals'
}
# The second launch should restore settings without stealing the draft.
[void][PanelCheck]::PostMessageW($h,786,2,0)
Start-Sleep -Milliseconds 250
if([PanelCheck]::IsWindowVisible($h)){throw 'Panel did not hide'}
foreach($attempt in 1,2){
    $other=Start-Process -FilePath "$dir/FastestMon.exe" -WindowStyle Hidden -PassThru
    if(!$other.WaitForExit(2500)){Stop-Process -InputObject $other; throw 'Duplicate instance stayed alive'}
    if($other.ExitCode){throw 'Second launch failed'}
    Start-Sleep -Milliseconds 600
    if(![PanelCheck]::IsWindowVisible($h)){throw 'Settings did not open on relaunch'}
    if($attempt -eq 1){
        [void][PanelCheck]::PostMessageW($h,513,1,$x+65536*[int](167*($r.bottom-$r.top)/646))
        Start-Sleep -Milliseconds 200
    }
}
[void][PanelCheck]::PostMessageW($h,786,1,0)
Start-Sleep -Milliseconds 350
$profile=Get-Content -Raw "$dir/profiles.json" | ConvertFrom-Json
if($profile.layouts[2].enabled[7]){throw 'Relaunch discarded pending edits'}
Close-AppliedSettings $h
if ([PanelCheck]::IsWindowVisible($h)){throw 'Apply changed hidden overlay visibility'}
'One instance per profile location and draft retention OK'
# Send the notification used for a left click by Explorer to this test window.
[void][PanelCheck]::PostMessageW($h,32819,1,514)
Start-Sleep -Milliseconds 350
$after=New-Object PanelCheck+Rect
[void][PanelCheck]::GetWindowRect($h,[ref]$after)
if(($r.right-$r.left) -ne ($after.right-$after.left)){throw 'Tray click did not open settings'}
'Tray notification OK'
# Exercise the global controls and both temporary hotkey slots on our HWND.
foreach($binding in 1,2){
    # Apply is transactional. A busy shortcut also prevents font changes.
    $keyName = if ($binding -eq 1) { 'Page Up' } else { 'Page Down' }
    if (![PanelCheck]::RegisterHotKey([IntPtr]::Zero,1901,0,(32+$binding))) {
        $code = [Runtime.InteropServices.Marshal]::GetLastWin32Error()
        throw "Cannot register $keyName for the isolated panel test (Windows error $code). Check running hotkey owners."
    }
    [void][PanelCheck]::UnregisterHotKey([IntPtr]::Zero,1901)
    if($binding -eq 2){
        [void][PanelCheck]::PostMessageW($h,786,3,0)
        Start-Sleep -Milliseconds 300
    }
    $clicks = if($binding -eq 1) {
        @(@(-1,516),@(504,74),@(470,215),@(320,545),@(560,72),@(60,72),@(480,608))
    } else {
        @(@(-1,516),@(504,74),@(470,215),@(480,608))
    }
    foreach($pt in $clicks){
        $ax=Get-PanelX $pt[0] $r
        $ay=[int]($pt[1]*($r.bottom-$r.top)/646)
        [void][PanelCheck]::PostMessageW($h,513,1,$ax+65536*$ay)
    }
    Start-Sleep -Milliseconds 400
    $saved=Get-Content -Raw "$dir/profiles.json" | ConvertFrom-Json
    if (!$saved.system_font -or (($binding -eq 1) -and ![string]::IsNullOrEmpty($saved.font_family)) -or (($binding -eq 2) -and $saved.font_family -ne 'Consolas')) { throw "Font preference mismatch $binding" }
    if ($binding -eq 1 -and $saved.alerts.repeat_min -ne 30) { throw "Alert settings mismatch $($saved.alerts.repeat_min)" }
    if($saved.hide_key -ne $binding -or $saved.everywhere){throw "Visibility preference mismatch $binding"}
    Close-AppliedSettings $h
    $slot=if($binding -eq 1){7}else{2}
    if ($binding -eq 1) {
        # The overlay was explicitly hidden before the interactive relaunch.
        [void][PanelCheck]::PostMessageW($h,786,$slot,0)
        Start-Sleep -Milliseconds 300
        if (![PanelCheck]::IsWindowVisible($h)) {throw 'Rebound key did not restore the hidden overlay'}
    }
    foreach($expected in $false,$true){
        [void][PanelCheck]::PostMessageW($h,786,$slot,0)
        $matched=$false
        for($try=0;$try -lt 15 -and !$matched;$try++){
            Start-Sleep -Milliseconds 100
            $matched=([PanelCheck]::IsWindowVisible($h) -eq $expected)
        }
        if(!$matched){throw 'Rebound key did not toggle panel'}
    }
}
'Both typefaces and Page Up / Page Down bindings applied'
function Send-PanelClick([int]$XPosition, [int]$YPosition) {
    $dx=Get-PanelX $XPosition $r
    $dy=[int]($YPosition*($r.bottom-$r.top)/646)
    [void][PanelCheck]::PostMessageW($h,513,1,$dx+65536*$dy)
}
# Cancel must discard the temporary language, theme and shortcut.
foreach($commit in $false,$true) {
    [void][PanelCheck]::PostMessageW($h,786,3,0)
    Start-Sleep -Milliseconds 300
    Send-PanelClick -1 516
    Send-PanelClick 122 76
    Send-PanelClick 264 76
    Send-PanelClick -1 338
    Send-PanelClick 500 477
    [void][PanelCheck]::PostMessageW($h,256,135,0) # F24 for reset statistics
    if ($commit) {Send-PanelClick 504 603} else {Send-PanelClick 294 603}
    Start-Sleep -Milliseconds 450
    $profile=Get-Content -Raw "$dir/profiles.json" | ConvertFrom-Json
    if($commit){
        Close-AppliedSettings $h
        if($profile.language -ne 'english' -or $profile.theme -ne 'graphite' -or $profile.bindings[5].key -ne 135) {throw 'Theme, language or shortcut did not apply'}
    } elseif ($profile.language -ne 'auto' -or $profile.theme -ne 'midnight' -or $null -ne $profile.bindings[5]) {throw 'Cancelled edits persisted'}
}
'Language, theme and custom hotkey apply and cancel OK'
}finally{if($h -and $h -ne [IntPtr]::Zero){[void][PanelCheck]::PostMessageW($h,786,4,0)};if(!$p.WaitForExit(3000)){Stop-Process -InputObject $p;throw 'Window did not close'};if($p.ExitCode -ne 0){throw 'Unexpected exit'}}

# Simulate an interrupted edit on the isolated portable copy.
$expected=Get-Content -Raw "$dir/profiles.bak" | ConvertFrom-Json
[IO.File]::WriteAllText("$dir/profiles.json", '{"current":')
$broken=(Get-FileHash "$dir/profiles.json").Hash
$p=Start-Process -FilePath "$dir/FastestMon.exe" -PassThru
$h=[IntPtr]::Zero
try {
    for($i=0;$i -lt 40 -and $h -eq [IntPtr]::Zero;$i++){
        Start-Sleep -Milliseconds 100
        $p.Refresh()
        $h=$p.MainWindowHandle
    }
    if($h -eq [IntPtr]::Zero){throw 'Recovery settings did not open'}
    $copies=@(Get-ChildItem "$dir/profiles-invalid-*.json")
    if ($copies.Count -ne 1 -or (Get-FileHash $copies[0].FullName).Hash -ne $broken) { throw 'Original profile not preserved' }
    Start-Sleep -Milliseconds 350
    [void][PanelCheck]::PostMessageW($h,786,1,0)
    for($i=0;$i -lt 30;$i++){
        try { if((Get-FileHash "$dir/profiles.json").Hash -ne $broken){ break } } catch {}
        Start-Sleep -Milliseconds 100
    }
    $restored=Get-Content -Raw "$dir/profiles.json" | ConvertFrom-Json
    if (($restored | ConvertTo-Json -Depth 8) -ne ($expected | ConvertTo-Json -Depth 8)) { throw 'Backup restore mismatch' }
    'Profile recovery and original file integrity OK'
} finally {
    if($h -and $h -ne [IntPtr]::Zero){[void][PanelCheck]::PostMessageW($h,786,4,0)}
    if(!$p.WaitForExit(3000)){Stop-Process -InputObject $p;throw 'Recovery window did not close'}
}

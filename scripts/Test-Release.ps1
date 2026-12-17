# Run in PowerShell 7 after packaging. The optional install test touches HKCU.
[CmdletBinding()]
param([switch]$Install, [string]$UpgradeFrom)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$version = (Select-String -Path "$root/Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"').Matches.Groups[1].Value
$dist = Join-Path $root 'dist'
$prefix = "FastestMon-$version"
$stage = New-Item -ItemType Directory -Path "$root/target/release-test-$([guid]::NewGuid())"
$exeHash = (Get-FileHash "$root/target/release/FastestMon.exe").Hash
$checksums = Get-Content "$dist/SHA256SUMS.txt"
foreach($suffix in 'source.zip','windows-x64-portable.zip','windows-x64-setup.exe'){
    $name = "$prefix-$suffix"
    $hash = (Get-FileHash -LiteralPath "$dist/$name").Hash
    if ("$hash  $name" -notin $checksums) { throw "Checksum mismatch for $name" }
}
Expand-Archive -LiteralPath "$dist/$prefix-windows-x64-portable.zip" -DestinationPath "$stage/portable"
if (!(Test-Path "$stage/portable/portable.flag")) { throw 'Missing portable flag' }
if (Test-Path "$stage/portable/profiles.json") { throw 'Personal settings in ZIP' }
function Test-FastestMonPackage([string]$Directory){
    $exe=Join-Path $Directory 'FastestMon.exe'
    if ((Get-FileHash $exe).Hash -ne $exeHash -or (Get-Item $exe).VersionInfo.ProductVersion -ne $version) { throw 'Binary mismatch' }
    foreach($item in 'LICENSE','CHANGELOG.md','README.md','README.ru.md','docs/GUIDE.md','docs/TESTING.md','docs/RESULTS.md','docs/DEVELOPMENT.md','docs/ROADMAP.md','docs/FEATURE_MATRIX.md','SECURITY.md','CONTRIBUTING.md','THIRD-PARTY-NOTICES.txt'){
        if((Get-FileHash "$Directory/$item").Hash -ne (Get-FileHash "$root/$item").Hash){throw "Different $item"}
    }
    $info=[Diagnostics.ProcessStartInfo]::new($exe)
    $info.UseShellExecute=$false
    $info.Environment['LOCALAPPDATA']="$stage/data"
    $info.WorkingDirectory=$Directory
    $info.Arguments="--smoke smoke.log --pid $PID --seconds 4"
    $test=[Diagnostics.Process]::Start($info)
    if(!$test.WaitForExit(20000)){ $test.Kill(); throw 'Smoke timeout' }
    if($test.ExitCode -or (Get-Content "$Directory/smoke.log" -Tail 1) -notmatch 'result=OK$'){throw "Smoke failed in $Directory"}
    Remove-Item -LiteralPath "$Directory/smoke.log"
    Write-Output "Verified $Directory"
}
Test-FastestMonPackage "$stage/portable"
if(!$Install){return}
$reg='HKCU:/Software/Microsoft/Windows/CurrentVersion/Uninstall/{A37814B1-0CF2-4D28-A74C-B9BA4652C6C9}_is1'
if(Test-Path $reg){throw 'Existing installation found. Use an isolated Windows account.'}
if($UpgradeFrom -and $UpgradeFrom -notmatch '^\d+\.\d+\.\d+$'){throw 'Expected a numeric version.'}
$dir=Join-Path $stage.FullName 'installed'
$sequence=if($UpgradeFrom){$UpgradeFrom,$version}else{$version}
$profile="$stage/data/FastestMon/profiles.json"
[void][IO.Directory]::CreateDirectory((Split-Path $profile))
# A valid non-default configuration. A broken migration fails the smoke check.
$layout=@{enabled=@($true)*14;rows=7;scale=110;right=$true}
@{current=2;layouts=@($layout,$layout,$layout)} | ConvertTo-Json -Depth 5 | Set-Content $profile -Encoding utf8
$original=(Get-FileHash $profile).Hash
try{
    foreach($v in $sequence){
        $setup="$dist/FastestMon-$v-windows-x64-setup.exe"
        $opts='/VERYSILENT /NORESTART /NOCLOSEAPPLICATIONS /SUPPRESSMSGBOXES /SP- /NOICONS /TASKS= /DIR="'+$dir+'"'
        $p=Start-Process -FilePath $setup -ArgumentList $opts -WindowStyle Hidden -Wait -PassThru
        if($p.ExitCode -or (Get-ItemProperty $reg).DisplayVersion -ne $v){throw "Setup failed for $v"}
        if(Test-Path "$dir/portable.flag"){throw 'Unexpected portable flag'}
        Write-Output "Installed $v"
    }
    Test-FastestMonPackage $dir
}finally{
    if(Test-Path -LiteralPath "$dir/unins000.exe"){
        $p=Start-Process -FilePath "$dir/unins000.exe" -ArgumentList '/VERYSILENT /NORESTART /SUPPRESSMSGBOXES' -WindowStyle Hidden -Wait -PassThru
        if($p.ExitCode -or (Test-Path $reg) -or (Test-Path "$dir/FastestMon.exe")){throw 'Uninstall failed'}
    }
}
if((Get-FileHash $profile).Hash -ne $original){throw 'Configuration changed'}
'Install, removal and settings integrity passed'

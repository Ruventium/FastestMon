#requires -Version 7.0
# Run the actual release sampler with the existing driver. No driver installation.
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
$dir=New-Item -ItemType Directory -Path "$root/target/cpu-$([guid]::NewGuid())"
$log="$dir/cpu.log"
$exe="$root/target/release/FastestMon.exe"
Add-Type -TypeDefinition @"
using System;
using System.Threading;
using System.Diagnostics;
public class CpuLoad {
    public static void Run() {
        var ts=new Thread[4];
        for(int i=0;i<ts.Length;i++) {
            ts[i]=new Thread(()=>{ var s=Stopwatch.StartNew(); while(s.ElapsedMilliseconds<6000) Thread.SpinWait(500); });
            ts[i].IsBackground=true;
            ts[i].Start();
        }
        foreach(var t in ts)t.Join();
    }
}
"@
$options='--smoke "'+$log+'" --pid '+$PID+' --seconds 19'
$p=Start-Process -FilePath $exe -ArgumentList $options -WorkingDirectory $dir.FullName -WindowStyle Hidden -PassThru -Verb RunAs
Start-Sleep -Seconds 6
if(!$p.HasExited){[CpuLoad]::Run()}
if(!$p.WaitForExit(20000)){throw 'CPU test timed out'}
$log
$lines=Get-Content -LiteralPath $log
$samples=@($lines | Where-Object {$_ -match '^cpu_sample_ms='})
$samples
$lines[-1]
if($p.ExitCode -or @($samples|Where-Object {$_ -match 'pawnio=ok '}).Count -lt 8){throw 'Too few valid temperature and power samples'}

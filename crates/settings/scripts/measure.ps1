# measures settings window startup, process tree memory and exe size: pwsh crates\settings\scripts\measure.ps1 -Runs 5 -Capture
param(
    [int] $Runs = 5,
    [switch] $Capture
)
$ErrorActionPreference = 'Stop'
$exe = Join-Path $PSScriptRoot '..\..\..\target\release\notchee-settings.exe' | Resolve-Path
$marks = Join-Path $env:TEMP 'notchee-settings-marks.txt'
$env:NOTCHEE_MARKS = $marks

Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Win {
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
}
'@

# captures only the window, never the desktop.
function Save-Window([IntPtr] $h, [string] $path) {
    $r = [Win+RECT]::new()
    [void][Win]::GetWindowRect($h, [ref]$r)
    $bmp = [System.Drawing.Bitmap]::new($r.R - $r.L, $r.B - $r.T)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $dc = $g.GetHdc()
    [void][Win]::PrintWindow($h, $dc, 2)
    $g.ReleaseHdc($dc)
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
}

function Get-Tree([int] $rootId) {
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name
    $ids = [System.Collections.Generic.List[int]]::new()
    $ids.Add($rootId)
    for ($i = 0; $i -lt $ids.Count; $i++) {
        foreach ($p in $all) { if ($p.ParentProcessId -eq $ids[$i] -and -not $ids.Contains([int]$p.ProcessId)) { $ids.Add([int]$p.ProcessId) } }
    }
    $ids
}

function Get-Memory([int[]] $ids) {
    $perf = Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Property IDProcess, WorkingSetPrivate, WorkingSet |
        Where-Object { $ids -contains [int]$_.IDProcess }
    [pscustomobject]@{
        Processes    = @($perf).Count
        PrivateWS_MB = [math]::Round(($perf | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB, 1)
        WS_MB        = [math]::Round(($perf | Measure-Object WorkingSet -Sum).Sum / 1MB, 1)
    }
}

$results = foreach ($run in 1..$Runs) {
    Remove-Item $marks -ErrorAction SilentlyContinue
    $t0 = [DateTimeOffset]::Now.ToUnixTimeMilliseconds()
    $proc = Start-Process $exe -PassThru
    $deadline = (Get-Date).AddSeconds(40)
    while (-not ((Test-Path $marks) -and (Select-String -Path $marks -Pattern '^icons ' -Quiet))) {
        if ((Get-Date) -gt $deadline) { throw "measurement timed out (run $run)" }
        Start-Sleep -Milliseconds 50
    }
    $m = @{}
    foreach ($line in Get-Content $marks) { $k, $v = $line -split ' '; $m[$k] = [double]$v - $t0 }
    Start-Sleep -Seconds 3
    $tree = Get-Tree $proc.Id
    $mem = Get-Memory $tree
    if ($Capture -and $run -eq $Runs) {
        $proc.Refresh()
        $shot = Join-Path $env:TEMP 'notchee-settings.png'
        Save-Window $proc.MainWindowHandle $shot
        Write-Host "window capture: $shot"
    }
    foreach ($id in $tree) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Seconds 1
    [pscustomobject]@{
        Run = $run; Shown_ms = $m['shown']; Names_ms = $m['names']; Icons_ms = $m['icons']
        Processes = $mem.Processes; PrivateWS_MB = $mem.PrivateWS_MB; WS_MB = $mem.WS_MB
    }
}
$results | Format-Table -AutoSize | Out-String | Write-Host

function Median($xs) { $s = @($xs | Sort-Object); $s[[math]::Floor($s.Count / 2)] }
$size = (Get-Item $exe).Length
[pscustomobject]@{
    Shown_ms     = Median $results.Shown_ms
    Names_ms     = Median $results.Names_ms
    Icons_ms     = Median $results.Icons_ms
    Processes    = Median $results.Processes
    PrivateWS_MB = Median $results.PrivateWS_MB
    WS_MB        = Median $results.WS_MB
    Size_MB      = [math]::Round($size / 1MB, 1)
} | Format-List | Out-String | Write-Host

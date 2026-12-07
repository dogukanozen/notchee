# drives the settings window via UI Automation and restores settings.toml afterwards: pwsh crates\settings\scripts\drive.ps1
param(
    # must be free: Win+Alt+K is the Windows 11 mic shortcut and recording rejects it as taken.
    [string[]] $Combos = @('Win+Alt+O', 'Win+Shift+D')
)
$ErrorActionPreference = 'Stop'
$exe = Join-Path $PSScriptRoot '..\..\..\target\release\notchee-settings.exe' | Resolve-Path
$marks = Join-Path $env:TEMP 'notchee-settings-marks.txt'
$env:NOTCHEE_MARKS = $marks
$settings = Join-Path $env:APPDATA 'Notchee\settings.toml'
$backup = Join-Path $env:TEMP 'notchee-settings-drive.bak'
$out = Join-Path $env:TEMP 'notchee-settings-drive'
New-Item -ItemType Directory -Force $out | Out-Null

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Win {
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int dx, int dy, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool RegisterHotKey(IntPtr h, int id, uint mods, uint vk);
    [DllImport("user32.dll")] public static extern bool UnregisterHotKey(IntPtr h, int id);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
}
'@

function Save-Window([IntPtr] $h, [string] $name) {
    $r = [Win+RECT]::new()
    [void][Win]::GetWindowRect($h, [ref]$r)
    $bmp = [System.Drawing.Bitmap]::new($r.R - $r.L, $r.B - $r.T)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $dc = $g.GetHdc()
    [void][Win]::PrintWindow($h, $dc, 2)
    $g.ReleaseHdc($dc)
    $bmp.Save((Join-Path $out "$name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
}

# the accessibility tree is built after the window, so the root is refetched on each try.
function Invoke-Button([IntPtr] $h, [string] $name) {
    $A = [System.Windows.Automation.AutomationElement]
    $cond = [System.Windows.Automation.AndCondition]::new(
        [System.Windows.Automation.PropertyCondition]::new($A::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button),
        [System.Windows.Automation.PropertyCondition]::new($A::NameProperty, $name))
    for ($i = 0; $i -lt 40; $i++) {
        $el = $A::FromHandle($h).FindFirst([System.Windows.Automation.TreeScope]::Descendants, $cond)
        if ($el) { $el.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke(); return }
        Start-Sleep -Milliseconds 250
    }
    throw "button not found: $name"
}

$vk = @{ Win = 0x5B; Ctrl = 0x11; Alt = 0x12; Shift = 0x10 }
function Send-Combo([string] $combo) {
    $keys = @($combo -split '\+' | ForEach-Object { if ($vk.ContainsKey($_)) { $vk[$_] } else { [int][char]$_.ToUpper() } })
    foreach ($k in $keys) { [Win]::keybd_event([byte]$k, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 30 }
    [array]::Reverse($keys)
    foreach ($k in $keys) { [Win]::keybd_event([byte]$k, 0, 2, [UIntPtr]::Zero); Start-Sleep -Milliseconds 30 }
}
function Get-ForegroundName {
    $fpid = 0u
    [void][Win]::GetWindowThreadProcessId([Win]::GetForegroundWindow(), [ref]$fpid)
    (Get-Process -Id $fpid -ErrorAction SilentlyContinue).ProcessName
}
function Get-IslandVisible {
    $p = Get-Process notchee -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($p -and $p.MainWindowHandle -ne 0) { [Win]::IsWindowVisible($p.MainWindowHandle) } else { $null }
}
function Get-Value([string] $key) {
    $m = Select-String -Path $settings -Pattern "^$key\s*=\s*(.*?)\s*(#.*)?$"
    if ($m) { $m.Matches[0].Groups[1].Value.Trim('"') } else { '(none)' }
}

$A = [System.Windows.Automation.AutomationElement]
function Get-Descendants([IntPtr] $h) {
    $A::FromHandle($h).FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
}
function Test-Text([IntPtr] $h, [string] $like) {
    [bool](Get-Descendants $h | Where-Object { $_.Current.Name -like $like } | Select-Object -First 1)
}
function Get-Toggle([IntPtr] $h, [string] $name) {
    foreach ($el in Get-Descendants $h) {
        $p = $null
        if ($el.Current.Name -eq $name -and $el.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$p)) {
            return $p.Current.ToggleState -eq [System.Windows.Automation.ToggleState]::On
        }
    }
    throw "switch not found: $name"
}

$run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
# UIA finds controls by their English names, so the language is pinned while the script runs.
function Set-Language([string] $tag) {
    $text = [IO.File]::ReadAllText($settings)
    $text = if ($text -match '(?m)^language\s*=') { $text -replace '(?m)^language\s*=[^\r\n]*', "language = `"$tag`"" }
            else { $text -replace '(?m)^\[appearance\][ \t]*$', "[appearance]`nlanguage = `"$tag`"" }
    [IO.File]::WriteAllText($settings, $text)
}
function Get-RunValue { (Get-ItemProperty $run -Name Notchee -ErrorAction SilentlyContinue).Notchee }

$hash = (Get-FileHash $settings).Hash
Copy-Item $settings $backup -Force
$runBefore = Get-RunValue
$proc = $null
try {
    Remove-Item $marks -ErrorAction SilentlyContinue
    Set-Language 'en'
    $proc = Start-Process $exe -PassThru
    while (-not ((Test-Path $marks) -and (Select-String -Path $marks -Pattern '^icons ' -Quiet))) { Start-Sleep -Milliseconds 100 }
    $proc.Refresh()
    $h = $proc.MainWindowHandle

    foreach ($page in 'General', 'Personalize', 'Theme', 'Shortcuts', 'Apps', 'Indicators', 'Notifications', 'About') {
        Invoke-Button $h $page
        Start-Sleep -Milliseconds 900
        Save-Window $h "page-$page"
    }

    Invoke-Button $h 'Shortcuts'
    Start-Sleep -Milliseconds 600
    foreach ($combo in $Combos) {
        $islandBefore = Get-IslandVisible
        Invoke-Button $h 'Record the hide and show shortcut'
        Start-Sleep -Milliseconds 800
        Send-Combo $combo
        Start-Sleep -Milliseconds 1200
        Save-Window $h "record-$($combo -replace '\+', '-')"
        [pscustomobject]@{
            Test = "hotkey $combo"; InFile = Get-Value 'hotkey'; Passed = ((Get-Value 'hotkey') -eq $combo)
            Foreground = Get-ForegroundName; IslandNotTriggered = ($islandBefore -eq (Get-IslandVisible))
        } | Format-List | Out-String | Write-Host
    }

    $before = Get-Value 'hotkey'
    if (-not [Win]::RegisterHotKey([IntPtr]::Zero, 0x7001, 0x4009, [uint][char]'J')) { throw 'could not hold Win+Alt+J' }
    try {
        Invoke-Button $h 'Record the hide and show shortcut'
        Start-Sleep -Milliseconds 800
        Send-Combo 'Win+Alt+J'
        Start-Sleep -Milliseconds 1200
        Save-Window $h 'record-conflict'
        [pscustomobject]@{
            Test = 'hotkey conflict'; InFile = Get-Value 'hotkey'; Warning = Test-Text $h '*used by another app*'
            Passed = ((Get-Value 'hotkey') -eq $before -and (Test-Text $h '*used by another app*'))
        } | Format-List | Out-String | Write-Host
    } finally {
        [void][Win]::UnregisterHotKey([IntPtr]::Zero, 0x7001)
    }

    # a left click in the empty center gives the page keyboard focus; UIA Invoke doesn't.
    $r = [Win+RECT]::new(); [void][Win]::GetWindowRect($h, [ref]$r)
    $mouse = @{ back = @(0x80, 0x100, 1); middle = @(0x20, 0x40, 0) }
    foreach ($want in 'back', 'off', 'middle') {
        [void][Win]::SetCursorPos(($r.L + $r.R) / 2, ($r.T + $r.B) / 2)
        [Win]::mouse_event(0x02, 0, 0, 0, [UIntPtr]::Zero); [Win]::mouse_event(0x04, 0, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 200
        Invoke-Button $h 'Record the lock mouse button'
        Start-Sleep -Milliseconds 500
        if ($want -eq 'off') {
            [Win]::keybd_event(0x08, 0, 0, [UIntPtr]::Zero); [Win]::keybd_event(0x08, 0, 2, [UIntPtr]::Zero)
        } else {
            $down, $up, $data = $mouse[$want]
            [Win]::mouse_event($down, 0, 0, $data, [UIntPtr]::Zero); Start-Sleep -Milliseconds 40
            [Win]::mouse_event($up, 0, 0, $data, [UIntPtr]::Zero)
        }
        Start-Sleep -Milliseconds 900
        Save-Window $h "lock-$want"
        [pscustomobject]@{
            Test = "lock button $want"; InFile = Get-Value 'lock'; Passed = ((Get-Value 'lock') -eq $want)
            StayedOnPage = Test-Text $h 'Lock'
        } | Format-List | Out-String | Write-Host
    }

    Invoke-Button $h 'General'
    Start-Sleep -Milliseconds 600

    # the heading shares the name; only an element supporting Toggle or Invoke is the switch.
    $named = [System.Windows.Automation.AutomationElement]::FromHandle($h).FindAll([System.Windows.Automation.TreeScope]::Descendants,
        [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty, 'Start with Windows'))
    $flip = $null
    foreach ($el in $named) {
        $p = $null
        if ($el.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$p)) { $flip = { $p.Toggle() }.GetNewClosure(); break }
        if ($el.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$p)) { $flip = { $p.Invoke() }.GetNewClosure(); break }
    }
    if (-not $flip) { throw 'Start with Windows switch not found' }
    & $flip; Start-Sleep -Milliseconds 600
    $afterFirst = Get-RunValue
    & $flip; Start-Sleep -Milliseconds 600
    $afterSecond = Get-RunValue
    $expected = '"' + (Join-Path (Split-Path $exe) 'notchee.exe') + '"'
    [pscustomobject]@{
        Test = 'start with Windows'; FirstClick = $afterFirst; SecondClick = $afterSecond
        Passed = (($runBefore -eq $null -and $afterFirst -eq $expected -and $afterSecond -eq $null) -or
                 ($runBefore -ne $null -and $afterFirst -eq $null -and $afterSecond -eq $expected))
    } | Format-List | Out-String | Write-Host

    $hudOutside = if ((Get-Value 'hud') -eq 'true') { 'false' } else { 'true' }
    $text = [IO.File]::ReadAllText($settings)
    if ($text -notmatch '(?m)^hud\s*=') { throw 'no hud line in the file' }
    [IO.File]::WriteAllText($settings, ($text -replace '(?m)^hud\s*=\s*\w+', "hud = $hudOutside"))
    Start-Sleep -Milliseconds 500
    Invoke-Button $h 'Theme'
    Start-Sleep -Milliseconds 600
    $theme = if ((Get-Value 'theme') -eq 'light') { 'Dark' } else { 'Light' }
    Invoke-Button $h $theme
    Start-Sleep -Milliseconds 1000
    $themeWant = @{ 'Light' = 'light'; 'Dark' = 'dark' }[$theme]
    [pscustomobject]@{
        Test = 'three-way save'; HudByHand = Get-Value 'hud'; ThemeFromUi = Get-Value 'theme'
        Passed = ((Get-Value 'hud') -eq $hudOutside -and (Get-Value 'theme') -eq $themeWant)
        CommentsKept = [bool](Select-String -Path $settings -Pattern '^# Briefly show the volume HUD' -Quiet)
    } | Format-List | Out-String | Write-Host

    $adaptBefore = Get-Value 'adapt'
    $flip = $null
    foreach ($el in Get-Descendants $h) {
        if ($el.Current.Name -ne 'Adapt to background') { continue }
        $p = $null
        if ($el.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$p)) { $flip = { $p.Toggle() }.GetNewClosure(); break }
        if ($el.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$p)) { $flip = { $p.Invoke() }.GetNewClosure(); break }
    }
    if (-not $flip) { throw 'Adapt to background switch not found' }
    & $flip; Start-Sleep -Milliseconds 800
    $adaptAfter = Get-Value 'adapt'
    $adaptShown = Get-Toggle $h 'Adapt to background'
    [pscustomobject]@{
        Test = 'adapt to background'; Before = $adaptBefore; After = $adaptAfter; InUi = $adaptShown
        Passed = ($adaptAfter -ne $adaptBefore -and $adaptAfter -in 'true', 'false' -and $adaptShown -eq ($adaptAfter -eq 'true'))
    } | Format-List | Out-String | Write-Host

    Invoke-Button $h 'Personalize'
    Start-Sleep -Milliseconds 600
    $hiddenBefore = Get-Value 'hidden'
    $systemBefore = Get-Toggle $h 'System'
    $flip = $null
    # the row header shares the name and exposes Invoke; pick only the switch.
    foreach ($el in Get-Descendants $h) {
        if ($el.Current.Name -ne 'System') { continue }
        $p = $null
        if ($el.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$p)) { $flip = { $p.Toggle() }.GetNewClosure(); break }
    }
    if (-not $flip) { throw 'System switch not found' }
    & $flip; Start-Sleep -Milliseconds 800
    $hiddenAfter = Get-Value 'hidden'
    $systemAfter = Get-Toggle $h 'System'
    $mediaEl = Get-Descendants $h | Where-Object { $_.Current.Name -eq 'Media' -and $_.Current.ControlType -ne [System.Windows.Automation.ControlType]::Text } | Select-Object -First 1
    [pscustomobject]@{
        Test = 'hide page'; Before = $hiddenBefore; After = $hiddenAfter; InUi = $systemAfter
        MediaLocked = ($mediaEl -and -not $mediaEl.Current.IsEnabled)
        Passed = ($hiddenAfter -ne $hiddenBefore -and $systemAfter -ne $systemBefore -and ($hiddenAfter -match 'system') -eq (-not $systemAfter))
    } | Format-List | Out-String | Write-Host
    # with Tauri's file drop handler on, HTML5 drag never starts from UIA or synthetic events, so a real mouse is used.
    $rect = { param($name) (Get-Descendants $h | Where-Object { $_.Current.Name -eq $name -and $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::Text } | Select-Object -First 1).Current.BoundingRectangle }
    # a press on a background window doesn't start a drag, so it's brought to front first.
    $ids = { (Get-Value 'order') -replace '[\[\]" ]', '' -split ',' }
    $before = & $ids
    $from = & $rect 'Timer'; $to = & $rect 'Shelf'
    [void][Win]::SetForegroundWindow($h); Start-Sleep -Milliseconds 300
    $x = [int]($from.X + 10); $y = [int]($from.Y + $from.Height / 2); $ty = [int]($to.Y + $to.Height / 2)
    [void][Win]::SetCursorPos($x, $y); Start-Sleep -Milliseconds 150
    [Win]::mouse_event(0x2, 0, 0, 0, [UIntPtr]::Zero)
    for ($s = 1; $s -le 20; $s++) { [void][Win]::SetCursorPos($x + $s, [int]($y + ($ty - $y) * $s / 20)); Start-Sleep -Milliseconds 30 }
    Start-Sleep -Milliseconds 200
    [Win]::mouse_event(0x4, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 900
    $after = & $ids
    [pscustomobject]@{
        Test = 'page order'; Before = $before -join ','; After = $after -join ','
        Passed = ($before.Count -eq 5 -and $after.IndexOf('timer') -eq $before.IndexOf('shelf'))
    } | Format-List | Out-String | Write-Host
    Save-Window $h 'personalize-after'

    Invoke-Button $h 'Indicators'
    Start-Sleep -Milliseconds 600
    $shown = Get-Toggle $h 'Volume indicator'
    [pscustomobject]@{
        Test = 'outside change'; InFile = Get-Value 'hud'; InUi = $shown
        Passed = ($shown -eq ((Get-Value 'hud') -eq 'true'))
    } | Format-List | Out-String | Write-Host

    Set-Language 'tr'
    Start-Sleep -Milliseconds 1200
    Save-Window $h 'language-tr'
    [pscustomobject]@{
        Test = 'language from the file'; InFile = Get-Value 'language'
        Passed = ((Test-Text $h 'Göstergeler') -and -not (Test-Text $h 'Indicators'))
    } | Format-List | Out-String | Write-Host
} finally {
    if ($proc) {
        foreach ($p in Get-CimInstance Win32_Process | Where-Object { $_.ParentProcessId -eq $proc.Id }) { Stop-Process -Id $p.ProcessId -Force -ErrorAction SilentlyContinue }
        Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
    }
    Copy-Item $backup $settings -Force
    if ($null -eq $runBefore) { Remove-ItemProperty $run -Name Notchee -ErrorAction SilentlyContinue }
    else { Set-ItemProperty $run -Name Notchee -Value $runBefore }
    Write-Host "Run entry restored: $(if ((Get-RunValue) -eq $runBefore) { 'same' } else { 'DIFFERENT' })"
    $back = (Get-FileHash $settings).Hash
    Write-Host "settings file restored: $(if ($back -eq $hash) { 'same hash' } else { "DIFFERENT HASH ($back)" })"
    Write-Host "captures: $out"
}

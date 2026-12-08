# builds the per-user installer from release exes with Inno Setup 6:
#   pwsh packaging/installer.ps1 -Version 0.1.0 -Arch x64 [-Channel nightly] [-Source target/release] [-Name file]
param(
    [Parameter(Mandatory)][string]$Version,
    [ValidateSet('x64', 'arm64')][string]$Arch = 'x64',
    [ValidateSet('stable', 'nightly')][string]$Channel = 'stable',
    [string]$Source,
    [string]$Output,
    [string]$Name
)
$ErrorActionPreference = 'Stop'

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if (-not $Source) { $Source = Join-Path $root 'target\release' }
if (-not $Output) { $Output = Join-Path $root 'dist' }
if (-not $Name) { $Name = "notchee-$Version-windows-$Arch-setup" }
foreach ($exe in 'notchee.exe', 'notchee-settings.exe') {
    if (-not (Test-Path (Join-Path $Source $exe))) { throw "$exe not found in $Source" }
}

$iscc = (Get-Command iscc -ErrorAction SilentlyContinue).Source
if (-not $iscc) {
    $iscc = @("${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $iscc) { throw 'Inno Setup 6 not found; install it with: winget install JRSoftware.InnoSetup' }

New-Item -ItemType Directory -Force $Output | Out-Null
& $iscc /Q "/DVersion=$Version" "/DArch=$Arch" "/DChannel=$Channel" "/DSource=$((Resolve-Path $Source).Path)" `
    "/DOutput=$((Resolve-Path $Output).Path)" "/DOutputName=$Name" (Join-Path $PSScriptRoot 'notchee.iss')
if ($LASTEXITCODE) { throw "ISCC failed with exit code $LASTEXITCODE" }
Write-Host "installer: $(Join-Path $Output "$Name.exe")"

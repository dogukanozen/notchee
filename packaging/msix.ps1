# builds the Store package from release exes with the Windows SDK's makepri and makeappx. The package is unsigned:
# the Store signs it. One architecture at a time, then -Bundle joins them into the .msixupload Partner Center takes.
#   pwsh packaging/msix.ps1 -Version 0.1.0 -Arch x64 [-Source target/release] [-Output dist/msix]
#   pwsh packaging/msix.ps1 -Version 0.1.0 -Bundle [-Output dist/msix]
# -KeepLayout leaves the package's folder next to it, to try the packaged build with Add-AppxPackage -Register.
# The identity comes from Partner Center (Product identity); the defaults only make a package to look at.
param(
    [Parameter(Mandatory)][string]$Version,
    [ValidateSet('x64', 'arm64')][string]$Arch = 'x64',
    [switch]$Bundle,
    [switch]$KeepLayout,
    [string]$Source,
    [string]$Output,
    [string]$IdentityName = 'Notchee.Local',
    [string]$Publisher = 'CN=Notchee Local',
    [string]$PublisherDisplayName = 'Notchee'
)
$ErrorActionPreference = 'Stop'

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if (-not $Source) { $Source = Join-Path $root 'target\release' }
if (-not $Output) { $Output = Join-Path $root 'dist\msix' }
if ($Version -notmatch '^\d+\.\d+\.\d+$') { throw "Version must be X.Y.Z, got $Version" }
# the fourth number belongs to the Store.
$full = "$Version.0"

function Tool([string]$name) {
    $host_arch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') { 'arm64' } else { 'x64' }
    $found = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\$host_arch\$name.exe", "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\$name.exe" -ErrorAction SilentlyContinue |
        Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
    if (-not $found) { throw "$name.exe not found; install the Windows SDK" }
    $found.FullName
}

function Run([string]$exe, [string[]]$arguments) {
    & $exe @arguments | Out-Host
    if ($LASTEXITCODE) { throw "$(Split-Path $exe -Leaf) failed with exit code $LASTEXITCODE" }
}

New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path

if ($Bundle) {
    $packages = Get-ChildItem $Output -Filter "notchee-$Version-*.msix"
    if (-not $packages) { throw "no notchee-$Version-*.msix in $Output" }
    $stage = Join-Path ([IO.Path]::GetTempPath()) "notchee-bundle-$PID"
    New-Item -ItemType Directory $stage | Out-Null
    try {
        $packages | Copy-Item -Destination $stage
        $joined = Join-Path $Output "notchee-$Version.msixbundle"
        Run (Tool 'makeappx') @('bundle', '/d', $stage, '/p', $joined, '/bv', $full, '/o')
        # an .msixupload is a zip holding the bundle.
        $upload = Join-Path $Output "notchee-$Version.msixupload"
        Remove-Item $upload -ErrorAction SilentlyContinue
        Compress-Archive -Path $joined -DestinationPath "$upload.zip"
        Move-Item "$upload.zip" $upload
        Write-Host "upload: $upload"
    } finally {
        Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
    }
    return
}

foreach ($exe in 'notchee.exe', 'notchee-settings.exe') {
    if (-not (Test-Path (Join-Path $Source $exe))) { throw "$exe not found in $Source" }
}
$layout = if ($KeepLayout) { Join-Path $Output "layout-$Arch" } else { Join-Path ([IO.Path]::GetTempPath()) "notchee-msix-$Arch-$PID" }
Remove-Item -Recurse -Force $layout -ErrorAction SilentlyContinue
New-Item -ItemType Directory $layout | Out-Null
try {
    Copy-Item (Join-Path $Source 'notchee.exe'), (Join-Path $Source 'notchee-settings.exe'), (Join-Path $root 'LICENSE') $layout
    Copy-Item -Recurse (Join-Path $PSScriptRoot 'assets') (Join-Path $layout 'assets')

    $escape = { param($v) [Security.SecurityElement]::Escape($v) }
    $manifest = (Get-Content -Raw (Join-Path $PSScriptRoot 'AppxManifest.xml')).
        Replace('${IdentityName}', (& $escape $IdentityName)).
        Replace('${Publisher}', (& $escape $Publisher)).
        Replace('${PublisherDisplayName}', (& $escape $PublisherDisplayName)).
        Replace('${Version}', $full).
        Replace('${Arch}', $Arch)
    if ($manifest -match '\$\{') { throw 'AppxManifest.xml has a value msix.ps1 does not fill' }
    [IO.File]::WriteAllText((Join-Path $layout 'AppxManifest.xml'), $manifest, [Text.UTF8Encoding]::new($false))

    # resources.pri lets Windows pick the scale and target size variants of each image.
    $pri = Tool 'makepri'
    $config = Join-Path $layout 'priconfig.xml'
    Run $pri @('createconfig', '/cf', $config, '/dq', 'en-US', '/o')
    # one resources.pri in the package; split resource packages only make sense for a bundle built by makeappx.
    [xml]$xml = Get-Content -Raw $config
    $xml.resources.SelectNodes('packaging') | ForEach-Object { [void]$xml.resources.RemoveChild($_) }
    $xml.Save($config)
    Run $pri @('new', '/pr', $layout, '/cf', $config, '/mn', (Join-Path $layout 'AppxManifest.xml'), '/of', (Join-Path $layout 'resources.pri'), '/o')
    Remove-Item $config

    $package = Join-Path $Output "notchee-$Version-$Arch.msix"
    Run (Tool 'makeappx') @('pack', '/d', $layout, '/p', $package, '/o')
    Write-Host "package: $package"
} finally {
    if (-not $KeepLayout) { Remove-Item -Recurse -Force $layout -ErrorAction SilentlyContinue }
}

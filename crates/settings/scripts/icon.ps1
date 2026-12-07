# renders icons/icon*.svg into icons/icon.ico with headless Edge; run it after changing an svg.
# icon.svg draws 48 and up, icon-32.svg 32 to 47, icon-16.svg below that.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$icons = (Resolve-Path (Join-Path $PSScriptRoot '..\icons')).Path
$sizes = 16, 20, 24, 32, 40, 48, 64, 256
$edge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe") |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $edge) { throw 'Microsoft Edge not found' }

function Source([int]$size) {
    if ($size -ge 48) { 'icon.svg' } elseif ($size -ge 32) { 'icon-32.svg' } else { 'icon-16.svg' }
}

$tmp = Join-Path ([IO.Path]::GetTempPath()) "notchee-icon-$PID"
New-Item -ItemType Directory $tmp | Out-Null
try {
    $x = 0
    $cells = foreach ($s in $sizes) { [pscustomobject]@{ Size = $s; X = $x }; $x += $s + 8 }
    $imgs = foreach ($c in $cells) {
        $src = 'file:///' + ((Join-Path $icons (Source $c.Size)) -replace '\\', '/')
        "<img src='$src' style='position:absolute;left:$($c.X)px;top:0;width:$($c.Size)px;height:$($c.Size)px'>"
    }
    Set-Content "$tmp\sheet.html" "<!doctype html><html><body style='margin:0;background:transparent'>$($imgs -join '')</body></html>" -Encoding utf8

    $page = 'file:///' + ("$tmp\sheet.html" -replace '\\', '/')
    Start-Process $edge -Wait -ArgumentList '--headless=new', '--disable-gpu', '--hide-scrollbars', '--force-device-scale-factor=1',
        '--default-background-color=00000000', "--user-data-dir=$tmp\profile", "--window-size=$x,256", "--screenshot=$tmp\sheet.png", $page
    if (-not (Test-Path "$tmp\sheet.png")) { throw 'Edge wrote no screenshot' }

    $sheet = [Drawing.Bitmap]::new("$tmp\sheet.png")
    try {
        $pngs = foreach ($c in $cells) {
            $bmp = $sheet.Clone([Drawing.Rectangle]::new($c.X, 0, $c.Size, $c.Size), [Drawing.Imaging.PixelFormat]::Format32bppArgb)
            $ms = [IO.MemoryStream]::new()
            $bmp.Save($ms, [Drawing.Imaging.ImageFormat]::Png)
            $bmp.Dispose()
            , $ms.ToArray()
        }
    } finally { $sheet.Dispose() }

    # ico: header, one directory entry per size, then each image as png
    $out = [IO.MemoryStream]::new()
    $w = [IO.BinaryWriter]::new($out)
    $w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
    $offset = 6 + 16 * $sizes.Count
    for ($i = 0; $i -lt $sizes.Count; $i++) {
        $side = [byte]($sizes[$i] % 256)
        $w.Write($side); $w.Write($side); $w.Write([byte]0); $w.Write([byte]0)
        $w.Write([uint16]1); $w.Write([uint16]32)
        $w.Write([uint32]$pngs[$i].Length); $w.Write([uint32]$offset)
        $offset += $pngs[$i].Length
    }
    foreach ($p in $pngs) { $w.Write([byte[]]$p) }
    [IO.File]::WriteAllBytes((Join-Path $icons 'icon.ico'), $out.ToArray())
    Write-Host "icon.ico: $($sizes -join ', ')"
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}

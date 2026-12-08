# renders icons/icon*.svg into icons/icon.ico, icons/icon-nightly.ico and the MSIX images in packaging/assets with
# headless Edge; run it after changing an svg. icon.svg draws 48 and up, icon-32.svg 32 to 47, icon-16.svg below that.
# Nightly is the same mark on a violet tile; the tray draws in the same violet (`features/tray.rs`).
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

$icons = (Resolve-Path (Join-Path $PSScriptRoot '..\icons')).Path
$assets = Join-Path $PSScriptRoot '..\..\..\packaging\assets'
$sizes = 16, 20, 24, 32, 40, 48, 64, 256
# the package's images: names Windows picks by scale or target size; the unplated ones sit on the taskbar as they are.
$images = [ordered]@{}
foreach ($s in @{ 100 = 44; 125 = 55; 150 = 66; 200 = 88; 400 = 176 }.GetEnumerator()) {
    $images["Square44x44Logo.scale-$($s.Key).png"] = $s.Value
}
foreach ($t in 16, 24, 32, 48, 256) {
    $images["Square44x44Logo.targetsize-$t.png"] = $t
    $images["Square44x44Logo.targetsize-${t}_altform-unplated.png"] = $t
}
$images['Square150x150Logo.scale-100.png'] = 150
$images['Square150x150Logo.scale-200.png'] = 300
$images['StoreLogo.scale-100.png'] = 50
$images['StoreLogo.scale-200.png'] = 100

$edge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe") |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $edge) { throw 'Microsoft Edge not found' }

# the tile's gradient, top and bottom.
$nightly = @{ '#2a2a30' = '#5b45c8'; '#0a0a0c' = '#1d1450' }

function Source([int]$size) {
    if ($size -ge 48) { 'icon.svg' } elseif ($size -ge 32) { 'icon-32.svg' } else { 'icon-16.svg' }
}

# renders each size from the svgs in $dir with one Edge screenshot; returns size -> png bytes.
function Render([string]$dir, [int[]]$all) {
    $x = 0
    $cells = foreach ($s in $all) { [pscustomobject]@{ Size = $s; X = $x }; $x += $s + 8 }
    $height = ($all | Measure-Object -Maximum).Maximum
    $imgs = foreach ($c in $cells) {
        $src = 'file:///' + ((Join-Path $dir (Source $c.Size)) -replace '\\', '/')
        "<img src='$src' style='position:absolute;left:$($c.X)px;top:0;width:$($c.Size)px;height:$($c.Size)px'>"
    }
    $html = Join-Path $dir 'sheet.html'
    $shot = Join-Path $dir 'sheet.png'
    Set-Content $html "<!doctype html><html><body style='margin:0;background:transparent'>$($imgs -join '')</body></html>" -Encoding utf8

    $page = 'file:///' + ($html -replace '\\', '/')
    Start-Process $edge -Wait -ArgumentList '--headless=new', '--disable-gpu', '--hide-scrollbars', '--force-device-scale-factor=1',
        '--default-background-color=00000000', "--user-data-dir=$tmp\profile", "--window-size=$x,$height", "--screenshot=$shot", $page
    if (-not (Test-Path $shot)) { throw 'Edge wrote no screenshot' }

    $sheet = [Drawing.Bitmap]::new($shot)
    try {
        $png = @{}
        foreach ($c in $cells) {
            $bmp = $sheet.Clone([Drawing.Rectangle]::new($c.X, 0, $c.Size, $c.Size), [Drawing.Imaging.PixelFormat]::Format32bppArgb)
            $ms = [IO.MemoryStream]::new()
            $bmp.Save($ms, [Drawing.Imaging.ImageFormat]::Png)
            $bmp.Dispose()
            $png[$c.Size] = $ms.ToArray()
        }
        $png
    } finally { $sheet.Dispose() }
}

# ico: header, one directory entry per size, then each image as png
function Write-Ico([hashtable]$png, [string]$path) {
    $out = [IO.MemoryStream]::new()
    $w = [IO.BinaryWriter]::new($out)
    $w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
    $offset = 6 + 16 * $sizes.Count
    foreach ($s in $sizes) {
        $side = [byte]($s % 256)
        $w.Write($side); $w.Write($side); $w.Write([byte]0); $w.Write([byte]0)
        $w.Write([uint16]1); $w.Write([uint16]32)
        $w.Write([uint32]$png[$s].Length); $w.Write([uint32]$offset)
        $offset += $png[$s].Length
    }
    foreach ($s in $sizes) { $w.Write([byte[]]$png[$s]) }
    [IO.File]::WriteAllBytes($path, $out.ToArray())
    Write-Host "$(Split-Path -Leaf $path): $($sizes -join ', ')"
}

$tmp = Join-Path ([IO.Path]::GetTempPath()) "notchee-icon-$PID"
New-Item -ItemType Directory $tmp | Out-Null
try {
    $stable = Join-Path $tmp 'stable'
    $violet = Join-Path $tmp 'nightly'
    New-Item -ItemType Directory $stable, $violet | Out-Null
    foreach ($svg in Get-ChildItem $icons -Filter 'icon*.svg') {
        Copy-Item $svg.FullName $stable
        $text = [IO.File]::ReadAllText($svg.FullName)
        foreach ($c in $nightly.GetEnumerator()) { $text = $text.Replace($c.Key, $c.Value) }
        [IO.File]::WriteAllText((Join-Path $violet $svg.Name), $text)
    }

    $png = Render $stable (@($sizes) + @($images.Values) | Sort-Object -Unique)
    Write-Ico $png (Join-Path $icons 'icon.ico')
    Write-Ico (Render $violet $sizes) (Join-Path $icons 'icon-nightly.ico')

    New-Item -ItemType Directory -Force $assets | Out-Null
    foreach ($i in $images.GetEnumerator()) {
        [IO.File]::WriteAllBytes((Join-Path $assets $i.Key), $png[$i.Value])
    }
    Write-Host "packaging/assets: $($images.Count) images"
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}

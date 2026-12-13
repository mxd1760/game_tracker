# Draws the app icon: a gamepad whose buttons are heatmap squares.
# Writes icon.png (window/taskbar) and icon.ico (the .exe) next to this script.
# Only needed when changing the design:  powershell -File assets/make_icon.ps1
Add-Type -AssemblyName System.Drawing
$ErrorActionPreference = 'Stop'

function New-RoundedRect([single]$x, [single]$y, [single]$w, [single]$h, [single]$r) {
    $p = New-Object Drawing.Drawing2D.GraphicsPath
    $d = 2 * $r
    $p.AddArc($x, $y, $d, $d, 180, 90)
    $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure()
    return , $p
}

function New-Brush([string]$hex) {
    return New-Object Drawing.SolidBrush ([Drawing.ColorTranslator]::FromHtml($hex))
}

# Everything is laid out on a 256x256 grid and scaled to the requested size.
function New-IconPng([int]$size) {
    $bmp = New-Object Drawing.Bitmap $size, $size, ([Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'
    $g.PixelOffsetMode = 'HighQuality'
    $g.ScaleTransform($size / 256, $size / 256)

    $g.FillPath((New-Brush '#0e4429'), (New-RoundedRect 4 4 248 248 54))

    # Gamepad body: right half, then the left half mirrored.
    $body = New-Object Drawing.Drawing2D.GraphicsPath
    $body.AddLine(128, 70, 172, 70)
    $body.AddBezier(172, 70, 206, 70, 219, 92, 226, 126)
    $body.AddBezier(226, 126, 234, 164, 234, 194, 211, 196)
    $body.AddBezier(211, 196, 190, 198, 182, 166, 162, 166)
    $body.AddLine(162, 166, 94, 166)
    $body.AddBezier(94, 166, 74, 166, 66, 198, 45, 196)
    $body.AddBezier(45, 196, 22, 194, 22, 164, 30, 126)
    $body.AddBezier(30, 126, 37, 92, 50, 70, 84, 70)
    $body.CloseFigure()
    $g.FillPath((New-Brush '#f4fbf6'), $body)

    # D-pad
    $dark = New-Brush '#0e4429'
    $g.FillRectangle($dark, 76, 92, 16, 52)
    $g.FillRectangle($dark, 58, 110, 52, 16)

    # Buttons: four heatmap days, or one solid block where four would blur.
    if ($size -lt 32) {
        $g.FillRectangle((New-Brush '#26a641'), 148, 94, 48, 48)
    } else {
        $g.FillPath((New-Brush '#8fdca0'), (New-RoundedRect 146 92 24 24 5))
        $g.FillPath((New-Brush '#39c653'), (New-RoundedRect 174 92 24 24 5))
        $g.FillPath((New-Brush '#1f8f3a'), (New-RoundedRect 146 120 24 24 5))
        $g.FillPath((New-Brush '#0e4429'), (New-RoundedRect 174 120 24 24 5))
    }

    $g.Dispose()
    $ms = New-Object IO.MemoryStream
    $bmp.Save($ms, [Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    return , $ms.ToArray()
}

[IO.File]::WriteAllBytes("$PSScriptRoot\icon.png", (New-IconPng 256))

# .ico = header, one 16-byte directory entry per size, then the PNGs themselves.
$sizes = 16, 20, 24, 32, 40, 48, 64, 128, 256
$images = @{}
foreach ($s in $sizes) { $images[$s] = New-IconPng $s }
$out = New-Object IO.MemoryStream
$w = New-Object IO.BinaryWriter $out
$w.Write([uint16]0); $w.Write([uint16]1); $w.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
foreach ($s in $sizes) {
    $dim = [byte]($s % 256) # 0 means 256
    $w.Write($dim); $w.Write($dim); $w.Write([byte]0); $w.Write([byte]0)
    $w.Write([uint16]1); $w.Write([uint16]32)
    $w.Write([uint32]$images[$s].Length); $w.Write([uint32]$offset)
    $offset += $images[$s].Length
}
foreach ($s in $sizes) { $w.Write([byte[]]$images[$s]) }
[IO.File]::WriteAllBytes("$PSScriptRoot\icon.ico", $out.ToArray())

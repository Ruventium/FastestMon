# Draw the installer sidebar at 3x scale so the grid stays sharp on high-DPI displays.
param([Parameter(Mandatory)][string] $OutputFile)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
$bitmap = [Drawing.Bitmap]::new(492,942,[Drawing.Imaging.PixelFormat]::Format24bppRgb)
$g = [Drawing.Graphics]::FromImage($bitmap)
$g.SmoothingMode = [Drawing.Drawing2D.SmoothingMode]::AntiAlias
$g.TextRenderingHint = [Drawing.Text.TextRenderingHint]::AntiAliasGridFit
$g.ScaleTransform(3,3)
$g.Clear([Drawing.ColorTranslator]::FromHtml('#120E20'))
$ink = [Drawing.SolidBrush]::new([Drawing.ColorTranslator]::FromHtml('#F0F4FB'))
$mint = [Drawing.SolidBrush]::new([Drawing.ColorTranslator]::FromHtml('#BA9AFF'))
$grid = [Drawing.Pen]::new([Drawing.ColorTranslator]::FromHtml('#302745'),0.5)
$trace = [Drawing.Pen]::new($mint,2)
$trace.LineJoin = [Drawing.Drawing2D.LineJoin]::Round
$font = [Drawing.Font]::new('Segoe UI',21,[Drawing.FontStyle]::Bold,[Drawing.GraphicsUnit]::Pixel)
$small = [Drawing.Font]::new('Segoe UI',10,[Drawing.FontStyle]::Bold,[Drawing.GraphicsUnit]::Pixel)
try {
    $logo = [Drawing.Icon]::new((Join-Path $PSScriptRoot 'FastestMon.ico'),128,128)
    try { $g.DrawIcon($logo,[Drawing.Rectangle]::new(17,14,38,38)) } finally { $logo.Dispose() }
    $g.DrawString('FastestMon',$font,$ink,14,54)
    $g.DrawString('WINDOWS   /   x64',$small,$mint,18,87)
    foreach ($x in 0..10) { $g.DrawLine($grid,2+16*$x,110,2+16*$x,238) }
    foreach ($y in 0..8) { $g.DrawLine($grid,0,110+16*$y,164,110+16*$y) }
    $values = 196,196,192,197,193,176,184,178,148,163,170,149,159,150,151,135,133,136,129,131,126,124
    for ($i=1;$i -lt $values.Count;$i++) {
        $g.DrawLine($trace,8*($i-1),$values[$i-1],8*$i,$values[$i])
    }
    $g.FillEllipse($mint,116,129,8,8)
    $g.DrawString('FPS    GPU    CPU    RAM',$small,$ink,18,275)
    $bitmap.Save($OutputFile,[Drawing.Imaging.ImageFormat]::Bmp)
} finally {
    foreach ($resource in $font,$small,$grid,$trace,$mint,$ink,$g,$bitmap) { $resource.Dispose() }
}

# 生成「咻DO」应用 logo 源图（1024×1024，PNG）。
#
# 为什么用脚本画而不是 AI 出图：字标必须逐字清晰、可复现，
# 交给图像模型经常把「咻」画糊或者多出笔画，脚本画出来的字标在任何尺寸都干净。
#
# 用法：pwsh tools/make_logo.ps1 <输出png>
# 生成的源图再交给 tools/make_icon.ps1 压成多尺寸 .ico。

Add-Type -AssemblyName System.Drawing

$out = $args[0]
if (-not $out) { throw "用法：make_logo.ps1 <输出png>" }

$size = 1024
$bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
$g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
$g.TextRenderingHint = [System.Drawing.Text.TextRenderingHint]::AntiAliasGridFit
$g.Clear([System.Drawing.Color]::Transparent)

function New-RoundedPath($x, $y, $w, $h, $r) {
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $d = $r * 2
    $path.AddArc($x, $y, $d, $d, 180, 90)
    $path.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $path.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90)
    $path.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $path.CloseFigure()
    return $path
}

# ---------- 底板：Win11 圆角 + 蓝色渐变 ----------
$tile = New-RoundedPath 0 0 $size $size 232
$rect = New-Object System.Drawing.Rectangle 0, 0, $size, $size
$grad = New-Object System.Drawing.Drawing2D.LinearGradientBrush $rect, ([System.Drawing.Color]::FromArgb(255, 58, 140, 242)), ([System.Drawing.Color]::FromArgb(255, 8, 74, 158)), 55.0
$blend = New-Object System.Drawing.Drawing2D.ColorBlend 3
$blend.Colors = @(
    [System.Drawing.Color]::FromArgb(255, 74, 156, 250),
    [System.Drawing.Color]::FromArgb(255, 0, 103, 192),
    [System.Drawing.Color]::FromArgb(255, 6, 66, 146)
)
$blend.Positions = @(0.0, 0.55, 1.0)
$grad.InterpolationColors = $blend
$g.FillPath($grad, $tile)

# 左上的柔光，让底板不至于死板
$glow = New-Object System.Drawing.Drawing2D.GraphicsPath
$glow.AddEllipse(-360, -420, 1180, 780)
$glowBrush = New-Object System.Drawing.Drawing2D.PathGradientBrush $glow
$glowBrush.CenterColor = [System.Drawing.Color]::FromArgb(46, 255, 255, 255)
$glowBrush.SurroundColors = @([System.Drawing.Color]::FromArgb(0, 255, 255, 255))
$g.SetClip($tile)
$g.FillPath($glowBrush, $glow)
$g.ResetClip()

# ---------- 字标：咻DO ----------
$fontCjk = New-Object System.Drawing.Font "Microsoft YaHei UI", 300, ([System.Drawing.FontStyle]::Bold), ([System.Drawing.GraphicsUnit]::Pixel)
$fontLat = New-Object System.Drawing.Font "Segoe UI", 300, ([System.Drawing.FontStyle]::Bold), ([System.Drawing.GraphicsUnit]::Pixel)
$white = [System.Drawing.Brushes]::White
$fmt = [System.Drawing.StringFormat]::GenericTypographic
$fmt.FormatFlags = $fmt.FormatFlags -bor [System.Drawing.StringFormatFlags]::MeasureTrailingSpaces

$cjkSize = $g.MeasureString("咻", $fontCjk, 1200, $fmt)
$latSize = $g.MeasureString("DO", $fontLat, 1200, $fmt)
$gap = 44
$totalW = $cjkSize.Width + $gap + $latSize.Width
$left = ($size - $totalW) / 2

# 让两张字面基线对齐：以各自字形高度居中后再微调
$centerY = 470
$cjkY = $centerY - $cjkSize.Height / 2
$latY = $centerY - $latSize.Height / 2 + ($cjkSize.Height - $latSize.Height) * 0.5

$g.DrawString("咻", $fontCjk, $white, $left, $cjkY, $fmt)
$g.DrawString("DO", $fontLat, $white, $left + $cjkSize.Width + $gap, $latY, $fmt)

# ---------- 速度线：字标下方一道「咻」的残影 ----------
$streaks = @(
    @{ y = 642; w = 700; h = 30; x = 162 },
    @{ y = 692; w = 500; h = 22; x = 230 },
    @{ y = 734; w = 320; h = 16; x = 300 }
)
foreach ($s in $streaks) {
    $p = New-RoundedPath $s.x $s.y $s.w $s.h ($s.h / 2)
    $brush = New-Object System.Drawing.Drawing2D.LinearGradientBrush (New-Object System.Drawing.Rectangle $s.x, $s.y, $s.w, $s.h), ([System.Drawing.Color]::FromArgb(235, 255, 255, 255)), ([System.Drawing.Color]::FromArgb(70, 255, 255, 255)), 0.0
    $g.FillPath($brush, $p)
}

$g.Dispose()
$bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
Write-Output $out

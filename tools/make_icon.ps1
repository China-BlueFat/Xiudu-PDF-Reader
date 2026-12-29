Add-Type -AssemblyName System.Drawing

$src = $args[0]
$dst = $args[1]
$pngDst = $args[2]

$source = [System.Drawing.Image]::FromFile($src)
$sizes = @(16, 20, 24, 32, 40, 48, 64, 128, 256)

function New-Resized($source, $size) {
    $bmp = New-Object System.Drawing.Bitmap $size, $size, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
    $g.Clear([System.Drawing.Color]::Transparent)
    $g.DrawImage($source, (New-Object System.Drawing.Rectangle 0, 0, $size, $size))
    $g.Dispose()
    return $bmp
}

# 逐像素取 BGRA，自下而上
function Get-Bgra($bmp, $size) {
    $rect = New-Object System.Drawing.Rectangle 0, 0, $size, $size
    $data = $bmp.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadOnly, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $stride = $data.Stride
    $bytes = New-Object byte[] ($stride * $size)
    [System.Runtime.InteropServices.Marshal]::Copy($data.Scan0, $bytes, 0, $bytes.Length)
    $bmp.UnlockBits($data)
    return ,@($bytes, $stride)
}

$entries = New-Object System.Collections.ArrayList
$payloads = New-Object System.Collections.ArrayList

foreach ($size in $sizes) {
    $bmp = New-Resized $source $size
    if ($size -ge 128) {
        # 大尺寸用 PNG 压缩条目
        $ms = New-Object System.IO.MemoryStream
        $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
        $payloads.Add($ms.ToArray()) | Out-Null
        $ms.Dispose()
    } else {
        # 小尺寸用 32 位 DIB（兼容性最好）
        $pair = Get-Bgra $bmp $size
        $pixels = $pair[0]
        $stride = $pair[1]
        $maskStride = [int](([math]::Floor(($size + 31) / 32)) * 4)
        $header = New-Object System.Collections.Generic.List[byte]
        $addU32 = { param($v) $header.Add([byte]($v -band 0xFF)); $header.Add([byte](($v -shr 8) -band 0xFF)); $header.Add([byte](($v -shr 16) -band 0xFF)); $header.Add([byte](($v -shr 24) -band 0xFF)) }
        & $addU32 40                    # biSize
        & $addU32 $size                 # biWidth
        & $addU32 ($size * 2)           # biHeight (XOR + AND)
        $header.Add(1); $header.Add(0)  # biPlanes
        $header.Add(32); $header.Add(0) # biBitCount
        & $addU32 0                     # biCompression = BI_RGB
        & $addU32 ($size * $size * 4)   # biSizeImage
        & $addU32 0; & $addU32 0        # ppm
        & $addU32 0; & $addU32 0        # clrUsed / important

        $ms = New-Object System.IO.MemoryStream
        $ms.Write($header.ToArray(), 0, $header.Count)
        # 行序翻转（DIB 自下而上）
        for ($y = $size - 1; $y -ge 0; $y--) {
            $ms.Write($pixels, $y * $stride, $size * 4)
        }
        # AND 掩码全 0（alpha 已经表达透明）
        $zero = New-Object byte[] ($maskStride * $size)
        $ms.Write($zero, 0, $zero.Length)
        $payloads.Add($ms.ToArray()) | Out-Null
        $ms.Dispose()
    }
    $entries.Add(@($size, $payloads[$payloads.Count - 1].Length)) | Out-Null
    $bmp.Dispose()
}

# 写 ICO
$out = New-Object System.IO.MemoryStream
$bw = New-Object System.IO.BinaryWriter $out
$bw.Write([uint16]0)               # reserved
$bw.Write([uint16]1)               # type = icon
$bw.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $size = $entries[$i][0]
    $length = $entries[$i][1]
    $bw.Write([byte]$(if ($size -ge 256) { 0 } else { $size }))
    $bw.Write([byte]$(if ($size -ge 256) { 0 } else { $size }))
    $bw.Write([byte]0)             # colors
    $bw.Write([byte]0)             # reserved
    $bw.Write([uint16]1)           # planes
    $bw.Write([uint16]32)          # bit count
    $bw.Write([uint32]$length)
    $bw.Write([uint32]$offset)
    $offset += $length
}
foreach ($payload in $payloads) {
    $bw.Write($payload)
}
$bw.Flush()
[System.IO.File]::WriteAllBytes($dst, $out.ToArray())
$bw.Dispose()

# 运行时窗口图标用 256 PNG
$big = New-Resized $source 256
$big.Save($pngDst, [System.Drawing.Imaging.ImageFormat]::Png)
$big.Dispose()
$source.Dispose()

"ico: $dst ($((Get-Item $dst).Length) bytes)  png: $pngDst"

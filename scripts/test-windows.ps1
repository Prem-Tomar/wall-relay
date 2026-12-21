$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
$previousFixtures = $env:WALLRELAY_FIXTURES
$previousEncoding = [Console]::OutputEncoding
try {
    [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
    $env:WALLRELAY_FIXTURES = Join-Path $PWD 'target\Horizons'
    New-Item -ItemType Directory -Force -Path $env:WALLRELAY_FIXTURES | Out-Null
    Add-Type -AssemblyName System.Drawing
    foreach ($i in 0..11) {
        $width, $height = if ($i -lt 6) { 7680, 4320 } else { 4320, 7680 }
        $image = [System.Drawing.Bitmap]::new($width, $height)
        $graphics = [System.Drawing.Graphics]::FromImage($image)
        $bounds = [System.Drawing.Rectangle]::new(0, 0, $width, $height)
        $sky = [System.Drawing.Drawing2D.LinearGradientBrush]::new(
            $bounds, [System.Drawing.Color]::FromArgb(22 + $i * 13, 68, 155),
            [System.Drawing.Color]::PeachPuff, [single]90)
        try {
            $graphics.FillRectangle($sky, $bounds)
            $graphics.FillEllipse([System.Drawing.Brushes]::LightYellow,
                [int]($width * (0.24 + 0.06 * ($i % 6))), [int]($height * 0.38), 750, 750)
            $graphics.FillEllipse([System.Drawing.Brushes]::DarkSlateBlue,
                -1000, [int]($height * 0.66), $width * 2, $height)
            $file = Join-Path $env:WALLRELAY_FIXTURES ('Horizon-{0:00}.jpg' -f $i)
            $image.Save($file, [System.Drawing.Imaging.ImageFormat]::Jpeg)
        } finally {
            $sky.Dispose()
            $graphics.Dispose()
            $image.Dispose()
        }
    }
    cargo build --release --locked --features ui-test --target-dir target
    if ($LASTEXITCODE) { throw 'Build failed' }
    & .\target\release\wall-relay.exe --verify --software
    if ($LASTEXITCODE) { throw 'Software renderer test failed' }
    & .\target\release\wall-relay.exe --verify
    if ($LASTEXITCODE) { throw 'GPU renderer test failed' }
} finally {
    $env:WALLRELAY_FIXTURES = $previousFixtures
    [Console]::OutputEncoding = $previousEncoding
    Pop-Location
}

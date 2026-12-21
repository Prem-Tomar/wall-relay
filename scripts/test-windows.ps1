$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
$previousFixtures = $env:WALLRELAY_FIXTURES
$previousVideo = $env:WALLRELAY_VIDEO_FIXTURE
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
    # FFmpeg is optional test tooling. Production playback uses the OS.
    if (Get-Command ffmpeg -ErrorAction SilentlyContinue) {
        $mixed = Join-Path $PWD 'target\Mixed Media'
        New-Item -ItemType Directory -Force -Path $mixed | Out-Null
        Copy-Item -LiteralPath (Join-Path $env:WALLRELAY_FIXTURES 'Horizon-00.jpg') -Destination (Join-Path $mixed 'A.jpg')
        Copy-Item -LiteralPath (Join-Path $env:WALLRELAY_FIXTURES 'Horizon-01.jpg') -Destination (Join-Path $mixed 'C.jpg')
        $env:WALLRELAY_VIDEO_FIXTURE = Join-Path $mixed 'B.mp4'
        ffmpeg -hide_banner -loglevel error -f lavfi -i "color=c=red:s=320x180:r=12:d=1,drawbox=y=90:w=320:h=90:color=blue:t=fill,drawbox=x=125:y=50:w=32:h=32:color=green:t=fill:enable='gte(t,0.5)'" -c:v libx264 -pix_fmt yuv420p -y $env:WALLRELAY_VIDEO_FIXTURE
        if ($LASTEXITCODE) { throw 'Video fixture generation failed' }
        cargo test --locked --release decode_fixture -- --ignored --nocapture
        if ($LASTEXITCODE) { throw 'Video decoder test failed' }
    } else {
        $env:WALLRELAY_VIDEO_FIXTURE = $null
        Write-Output 'Skipping the mixed media checks because ffmpeg is unavailable.'
    }
    cargo build --release --locked --features ui-test --target-dir target
    if ($LASTEXITCODE) { throw 'Build failed' }
    & .\target\release\wall-relay.exe --verify --software
    if ($LASTEXITCODE) { throw 'Software renderer test failed' }
    & .\target\release\wall-relay.exe --verify
    if ($LASTEXITCODE) { throw 'GPU renderer test failed' }
} finally {
    $env:WALLRELAY_FIXTURES = $previousFixtures
    $env:WALLRELAY_VIDEO_FIXTURE = $previousVideo
    [Console]::OutputEncoding = $previousEncoding
    Pop-Location
}

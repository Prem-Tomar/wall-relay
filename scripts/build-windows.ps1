$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    cargo build --locked --release --target-dir target
    if ($LASTEXITCODE) { throw 'Build failed' }
    New-Item -ItemType Directory -Force -Path dist | Out-Null
    Copy-Item -LiteralPath target\release\wall-relay.exe -Destination dist\WallRelay.exe
    Copy-Item -LiteralPath LICENSE -Destination dist\LICENSE
    Write-Host "Built $PWD\dist\WallRelay.exe"
} finally {
    Pop-Location
}

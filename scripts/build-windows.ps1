param([switch]$Arm64)
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    $output = 'dist'
    $binary = 'target\release\wall-relay.exe'
    if ($Arm64) {
        $output = 'dist\arm64'
        $binary = 'target\aarch64-pc-windows-msvc\release\wall-relay.exe'
        cargo build --locked --release --target-dir target --target aarch64-pc-windows-msvc
    } else {
        cargo build --locked --release --target-dir target
    }
    if ($LASTEXITCODE) { throw 'Build failed' }
    $bytes = [IO.File]::ReadAllBytes((Resolve-Path $binary).Path)
    $machine = [BitConverter]::ToUInt16($bytes, [BitConverter]::ToInt32($bytes, 60) + 4)
    if ($Arm64 -and $machine -ne 0xaa64) { throw 'Expected ARM64 binary' }
    if (!$Arm64 -and $machine -ne 0x8664) { throw 'Use -Arm64 to package a native ARM64 build' }
    New-Item -ItemType Directory -Force -Path $output | Out-Null
    Copy-Item -LiteralPath $binary -Destination "$output\WallRelay.exe"
    Copy-Item -LiteralPath LICENSE -Destination "$output\LICENSE"
    Write-Host "Built $PWD\$output\WallRelay.exe"
} finally {
    Pop-Location
}

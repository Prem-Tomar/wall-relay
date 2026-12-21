param([string]$Compiler, [switch]$Arm64)
$ErrorActionPreference = 'Stop'
Push-Location (Join-Path $PSScriptRoot '..')
try {
    if (!$Compiler) {
        $Compiler = @(
            'target\inno\ISCC.exe'
            "$env:LOCALAPPDATA\Programs\Inno Setup 7\ISCC.exe"
            "$env:ProgramFiles\Inno Setup 7\ISCC.exe"
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
            ([Environment]::GetFolderPath('ProgramFilesX86') + '\Inno Setup 6\ISCC.exe')
        ) | Where-Object {Test-Path -LiteralPath $_} | Select-Object -First 1
    }
    if (!$Compiler) { throw 'Install Inno Setup or pass -Compiler with the path to ISCC.exe.' }
    & .\scripts\build-windows.ps1 -Arm64:$Arm64
    $target = if ($Arm64) {'target\aarch64-pc-windows-msvc'} else {'target'}
    $icon = Get-ChildItem "$target\release\build\wall-relay-*\out\WallRelay.ico" |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    Copy-Item -LiteralPath $icon.FullName -Destination target\WallRelay.ico
    if ($Arm64) {
        & $Compiler /Qp /DNativeArm64 windows\WallRelay.iss
    } else {
        & $Compiler /Qp windows\WallRelay.iss
    }
    if ($LASTEXITCODE) { throw 'Installer build failed' }
    $name = if ($Arm64) {'WallRelay-Setup-arm64.exe'} else {'WallRelay-Setup.exe'}
    Write-Host "Built $PWD\dist\$name"
} finally {
    Pop-Location
}

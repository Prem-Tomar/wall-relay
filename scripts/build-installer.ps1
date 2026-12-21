param([string]$Compiler)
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
    & .\scripts\build-windows.ps1
    $icon = Get-ChildItem 'target\release\build\wall-relay-*\out\WallRelay.ico' |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    Copy-Item -LiteralPath $icon.FullName -Destination target\WallRelay.ico
    & $Compiler /Qp windows\WallRelay.iss
    if ($LASTEXITCODE) { throw 'Installer build failed' }
    Write-Host "Built $PWD\dist\WallRelay-Setup.exe"
} finally {
    Pop-Location
}

# Checks, tests and builds Task Winlu. Usage: powershell -ExecutionPolicy Bypass -File scripts\build-windows.ps1
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)

function Step { param([string[]]$Arguments)
    & cargo @Arguments
    if ($LASTEXITCODE -ne 0) { throw "cargo $($Arguments -join ' ') failed" }
}

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "Rust is missing. See 'Setup on Windows' in README.md."
}
$target = 'x86_64-pc-windows-msvc'
Step @('clippy', '--all-targets', '--target', $target, '--', '-D', 'warnings')
Step @('test', '--target', $target)
Step @('build', '--release', '--target', $target)
New-Item -ItemType Directory -Force dist\windows | Out-Null
Copy-Item "target\$target\release\taskwinlu.exe" dist\windows\taskwinlu.exe
$size = (Get-Item dist\windows\taskwinlu.exe).Length / 1MB
Write-Host ("Built dist\windows\taskwinlu.exe ({0:N1} MB)" -f $size)

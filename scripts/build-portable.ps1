param(
  [switch]$WithInstaller
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root

try {
  Write-Host '==> Building frontend (TypeScript + Vite)...' -ForegroundColor Cyan
  npm.cmd run build
  if ($LASTEXITCODE -ne 0) { throw "Frontend build failed ($LASTEXITCODE)" }

  if ($WithInstaller) {
    Write-Host '==> Building Tauri release + NSIS installer...' -ForegroundColor Cyan
    npx.cmd tauri build
  } else {
    Write-Host '==> Building Tauri portable release binary (--no-bundle)...' -ForegroundColor Cyan
    npx.cmd tauri build --no-bundle
  }
  if ($LASTEXITCODE -ne 0) { throw "Tauri build failed ($LASTEXITCODE)" }

  $srcExe = Join-Path $root 'src-tauri\target\release\modeldock.exe'
  if (-not (Test-Path $srcExe)) {
    throw "Expected binary not found at $srcExe"
  }

  $outDir = Join-Path $root 'dist-portable'
  New-Item -ItemType Directory -Force -Path $outDir | Out-Null
  $dstExe = Join-Path $outDir 'ModelDock.exe'
  Copy-Item -Path $srcExe -Destination $dstExe -Force

  $info = Get-Item $dstExe
  $sizeMB = [math]::Round($info.Length / 1MB, 2)
  $hash = (Get-FileHash -Path $dstExe -Algorithm SHA256).Hash

  Write-Host ''
  Write-Host '=== Portable Build Ready ===' -ForegroundColor Green
  Write-Host "File   : $dstExe"
  Write-Host "Size   : $sizeMB MB ($($info.Length) bytes)"
  Write-Host "SHA256 : $hash"
  Write-Host 'Copy ModelDock.exe to any Windows 10/11 x64 PC and double-click to run.'
}
finally {
  Pop-Location
}

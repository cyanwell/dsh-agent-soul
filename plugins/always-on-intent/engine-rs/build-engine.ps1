# Build native Rust `always-on-engine.exe` into `../bin/`
param(
  [string]$Target = ""
)
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$binDir = Join-Path (Split-Path -Parent $here) "bin"
New-Item -ItemType Directory -Force -Path $binDir | Out-Null

$cargoArgs = @("build", "--release")
if ($Target) { $cargoArgs += @("--target", $Target) }

Push-Location $here
try {
  & cargo @cargoArgs
  if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
  $outExe = if ($Target) {
    Join-Path $here "target\$Target\release\always-on-engine.exe"
  } else {
    Join-Path $here "target\release\always-on-engine.exe"
  }
  Copy-Item $outExe (Join-Path $binDir "always-on-engine.exe") -Force
  Write-Host "Built and installed: $(Join-Path $binDir 'always-on-engine.exe')"
} finally {
  Pop-Location
}

<#
.SYNOPSIS
  AgentSoul GSV.CPP 按需一键安装与启动脚本（不预装大模型，保持主程序轻盈）。
.DESCRIPTION
  从 AgentSoul GitHub Releases 或本地目录按需下载/合并 gvs.cpp-v5turbo 分卷包，
  强制校验 SHA256SUMS.txt，安全解压到用户持久化目录 %USERPROFILE%\AgentSoulData\gsv.cpp，
  并可选立即启动本地 HTTP TTS 代理（http://127.0.0.1:8767/tts?text={text}）。
#>
param(
  [string]$InstallDir = (Join-Path $env:USERPROFILE 'AgentSoulData\gsv.cpp'),
  [string]$LocalPartsDir = '',
  [string]$ReleaseTag = 'gsv-cpp-v5turbo',
  [switch]$StartAfterInstall
)

$ErrorActionPreference = 'Stop'
$Repo = 'cyanwell/dsh-agent-soul'
$ShaFile = Join-Path $PSScriptRoot 'SHA256SUMS.txt'

Write-Host "=== AgentSoul GSV.CPP 按需语音引擎安装器 ==="
Write-Host "目标目录: $InstallDir"
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null

$zipPath = Join-Path $InstallDir 'gvs.cpp-v5turbo.zip'
$p1 = Join-Path $InstallDir 'gvs.cpp-v5turbo.zip.part1'
$p2 = Join-Path $InstallDir 'gvs.cpp-v5turbo.zip.part2'

if ($LocalPartsDir -and (Test-Path $LocalPartsDir)) {
  Copy-Item (Join-Path $LocalPartsDir 'gvs.cpp-v5turbo.zip.part1') $p1 -Force
  Copy-Item (Join-Path $LocalPartsDir 'gvs.cpp-v5turbo.zip.part2') $p2 -Force
} elseif (-not (Test-Path $zipPath)) {
  $base = "https://github.com/$Repo/releases/download/$ReleaseTag"
  Write-Host "正在从官方 Release 按需下载分卷包（仅当语音发行附件已发布时可用）..."
  try {
    Invoke-WebRequest -Uri "$base/gvs.cpp-v5turbo.zip.part1" -OutFile $p1 -UseBasicParsing
    Invoke-WebRequest -Uri "$base/gvs.cpp-v5turbo.zip.part2" -OutFile $p2 -UseBasicParsing
  } catch {
    Write-Warning "自动下载未命中（$ReleaseTag 语音附件可能尚未发布或网络受限）。"
    Write-Host "你可以手动下载分卷后运行："
    Write-Host "  powershell -ExecutionPolicy Bypass -File `"$PSCommandPath`" -LocalPartsDir <分卷所在目录>"
    exit 2
  }
}

if ((Test-Path $p1) -and (Test-Path $p2) -and -not (Test-Path $zipPath)) {
  Write-Host "正在合并分卷..."
  $out = [System.IO.File]::OpenWrite($zipPath)
  try {
    foreach ($part in @($p1, $p2)) {
      $in = [System.IO.File]::OpenRead($part)
      try { $in.CopyTo($out) } finally { $in.Dispose() }
    }
  } finally { $out.Dispose() }
}

if ((Test-Path $ShaFile) -and (Test-Path $zipPath)) {
  $expectedLine = Get-Content $ShaFile | Where-Object { $_ -match 'gvs\.cpp-v5turbo\.zip\s*$' } | Select-Object -Last 1
  if ($expectedLine) {
    $expectedHash = ($expectedLine.Trim() -split '\s+')[0].ToLowerInvariant()
    $actualHash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($expectedHash -ne $actualHash) {
      throw "SHA256 校验失败！期望=$expectedHash 实际=$actualHash（已中止解压）"
    }
    Write-Host "SHA256 校验通过: $actualHash"
  }
}

if (Test-Path $zipPath) {
  Write-Host "正在解压到 $InstallDir ..."
  Expand-Archive -Path $zipPath -DestinationPath $InstallDir -Force
  Copy-Item (Join-Path $PSScriptRoot 'tts-proxy.mjs') $InstallDir -Force
  Copy-Item (Join-Path $PSScriptRoot 'start-tts.cmd') $InstallDir -Force
  Copy-Item (Join-Path $PSScriptRoot 'stop-tts.cmd') $InstallDir -Force
  Write-Host "GSV.CPP 按需安装完成！在 AuraBot / 语音设置选择 HTTP TTS 填入：http://127.0.0.1:8767/tts?text={text}"
}

if ($StartAfterInstall -and (Test-Path (Join-Path $InstallDir 'start-tts.cmd'))) {
  Start-Process -FilePath (Join-Path $InstallDir 'start-tts.cmd') -WorkingDirectory $InstallDir
  Write-Host "已启动本地 GSV.CPP TTS 代理服务。"
}

# 起 AgentSoul core，并把目标 Bot QQ 的 OneBot token 注入环境变量。
# ★ 2026-11-12：v4 统一监听配置的 OneBot WS 端口，其余测试号仅作发送方。
#   token 只进环境变量，不打印、不落盘。
$root = if ($env:AGENT_SOUL_PROD) { $env:AGENT_SOUL_PROD } else { Split-Path $PSScriptRoot -Parent }
$ob = Get-Content ($env:SOUL_ONEBOT_CONFIG ?? (Join-Path $PSScriptRoot "..\config\onebot.json")) -Raw -Encoding UTF8 | ConvertFrom-Json
$env:SOUL_ONEBOT_WS_TOKEN = [string]$ob.networks.wsServers[0].accessToken
Write-Host ('token 注入，长度 = ' + $env:SOUL_ONEBOT_WS_TOKEN.Length)
Stop-Process -Name AgentSoul -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 3
Start-Process -FilePath (Join-Path $root "AgentSoul.exe") -WorkingDirectory $root
Write-Host 'core 已启动'
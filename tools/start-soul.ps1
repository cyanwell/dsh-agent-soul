# 起 AgentSoul core，并把主Bot号（10000002）的 OneBot token 注入环境变量。
# ★ 2026-11-12：v4 统一听主Bot号（3003）。10000001 只用来做测试发送方。
#   token 只进环境变量，不打印、不落盘。
$root = "<AgentSoulInstallDir>"
$ob = Get-Content "<OneBotConfigPath>" -Raw -Encoding UTF8 | ConvertFrom-Json
$env:SOUL_ONEBOT_WS_TOKEN = [string]$ob.networks.wsServers[0].accessToken
Write-Host ('token 注入，长度 = ' + $env:SOUL_ONEBOT_WS_TOKEN.Length)
Stop-Process -Name AgentSoul -Force -ErrorAction SilentlyContinue
Start-Sleep -Seconds 3
Start-Process -FilePath (Join-Path $root "AgentSoul.exe") -WorkingDirectory $root
Write-Host 'core 已启动'
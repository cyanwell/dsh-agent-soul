@echo off
chcp 65001 >nul
rem 起 AgentSoul core。token 必须与 config 里 ingress.onebot.wsUrl 是同一个号：
rem   ws 3003 -> 10000002（主Bot号，主用）    ws 3001 -> 10000001（备用）
setlocal
set "ROOT=<AgentSoulInstallDir>"
set "CFG=<OneBotConfigPath>"
for /f "usebackq delims=" %%a in (powershell -NoProfile -Command "=Get-Content '%CFG%' -Raw|ConvertFrom-Json; .networks.wsServers[0].accessToken") do set "SOUL_ONEBOT_WS_TOKEN=%%a"
if not defined SOUL_ONEBOT_WS_TOKEN (
  echo [x] 没读到 token
  exit /b 1
)
taskkill /IM AgentSoul.exe /F >nul 2>&1
timeout /t 3 /nobreak >nul
start "" "%ROOT%\AgentSoul.exe"
echo [ok] core 已启动（听主Bot号 3003）
endlocal

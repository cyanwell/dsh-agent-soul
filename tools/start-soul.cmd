@echo off
chcp 65001 >nul
rem 起 AgentSoul core。token 必须与 config 里 ingress.onebot.wsUrl 是同一个号：
rem   ws 3003 -> <botQQ>（主用）    ws 3001 -> <altQQ>（备用）
setlocal
if "%ROOT%"=="" if not "%AGENT_SOUL_PROD%"=="" set "ROOT=%AGENT_SOUL_PROD%"
if "%ROOT%"=="" set "ROOT=%~dp0.."
set "CFG=%SOUL_ONEBOT_CONFIG%"
rem ★ 正确写法照抄 start-with-onebot.cmd：usebackq + 反引号 = 执行命令；
rem   (Get-Content ...).networks 直接取属性，不用 $ 变量（$ 在 cmd 里会被当变量吃掉）。
rem   旧的写成 in (powershell ... "=Get-Content ...; .networks...") —— 少了反引号、
rem   $ 被吃掉、还用了分号，三个错叠在一起，for /f 什么也取不到，
rem   于是下面 if not defined 直接 exit /b 1，**AgentSoul 根本起不来**。
for /f "usebackq delims=" %%a in (`powershell -NoProfile -Command "(Get-Content '%CFG%' -Raw -Encoding UTF8 | ConvertFrom-Json).networks.wsServers[0].accessToken"`) do set "SOUL_ONEBOT_WS_TOKEN=%%a"
if not defined SOUL_ONEBOT_WS_TOKEN (
  echo [x] 没读到 token
  exit /b 1
)
taskkill /IM AgentSoul.exe /F >nul 2>&1
timeout /t 3 /nobreak >nul
start "" "%ROOT%\AgentSoul.exe"
echo [ok] core 已启动（听 OneBot 3003）
endlocal

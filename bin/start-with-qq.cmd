@echo off
chcp 65001 >nul
rem 通用 QQ 启动器（2026-12-02）：只有要接 QQ（OneBot 网关）时才需要它；平时直接双击 AgentSoul.exe。
rem
rem 用法：bin\start-with-qq.cmd "<OneBot 网关配置 json 的完整路径>"
rem   或先设环境变量 SOUL_ONEBOT_CONFIG=<同上>，再运行本脚本。
rem
rem 它只做一件事：从 OneBot 网关配置里读 networks.wsServers[0].accessToken，放进
rem SOUL_ONEBOT_WS_TOKEN 环境变量，再启动 AgentSoul.exe（token 只在这个进程的环境里，不写进任何文件）。
rem ★ 读不到 token 不会拦着不启动 —— 程序照常起来，只是 QQ 那条线连不上（界面会显示「没连上网关」）。
setlocal
set "ROOT=%~dp0..\..\.."
if not exist "%ROOT%\AgentSoul.exe" set "ROOT=%~dp0.."
set "CFG=%~1"
if "%CFG%"=="" set "CFG=%SOUL_ONEBOT_CONFIG%"
if "%CFG%"=="" goto notoken
if not exist "%CFG%" (
  echo [!] 找不到 OneBot 配置：%CFG%
  goto notoken
)
for /f "usebackq delims=" %%a in (`powershell -NoProfile -Command "(Get-Content -LiteralPath '%CFG%' -Raw -Encoding UTF8 | ConvertFrom-Json).networks.wsServers[0].accessToken"`) do set "SOUL_ONEBOT_WS_TOKEN=%%a"
if not defined SOUL_ONEBOT_WS_TOKEN goto notoken
echo [ok] 已读到 OneBot token（只放进本次启动的环境变量）
goto start
:notoken
echo [!] 没有 OneBot token：AgentSoul 照常启动，但 QQ 连不上。用法见本文件开头。
:start
if not exist "%ROOT%\AgentSoul.exe" (
  echo [x] 找不到 AgentSoul.exe（按安装目录结构找的：%ROOT%）
  exit /b 1
)
start "" "%ROOT%\AgentSoul.exe"
endlocal

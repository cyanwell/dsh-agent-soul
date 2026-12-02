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
rem ★ 还要在 config.json 里告诉 core 去哪个环境变量取 token（默认不取）：
rem     "events": { "ingress": { "mode": "direct-ws",
rem       "onebot": { "wsUrl": "ws://127.0.0.1:<网关端口>", "tokenEnv": "SOUL_ONEBOT_WS_TOKEN" } } }
setlocal
set "ROOT=%~dp0..\..\.."
if not exist "%ROOT%\AgentSoul.exe" set "ROOT=%~dp0.."
rem 先清掉：外面环境里残留的旧 token 不能冒充「这次读到了」
set "SOUL_ONEBOT_WS_TOKEN="
set "CFG=%~1"
if "%CFG%"=="" set "CFG=%SOUL_ONEBOT_CONFIG%"
if "%CFG%"=="" goto notoken
if not exist "%CFG%" (
  echo [!] 找不到 OneBot 配置文件（第一个参数或 SOUL_ONEBOT_CONFIG）
  goto notoken
)
rem 路径经环境变量交给 PowerShell（不拼进命令行：路径里有单引号 / 括号 / ^& 时不会被当成命令）
set "SOUL_ONEBOT_CONFIG_PATH=%CFG%"
for /f "usebackq delims=" %%a in (`powershell -NoProfile -Command "(Get-Content -LiteralPath $env:SOUL_ONEBOT_CONFIG_PATH -Raw -Encoding UTF8 | ConvertFrom-Json).networks.wsServers[0].accessToken"`) do set "SOUL_ONEBOT_WS_TOKEN=%%a"
set "SOUL_ONEBOT_CONFIG_PATH="
if not defined SOUL_ONEBOT_WS_TOKEN goto notoken
echo [ok] 已读到 OneBot token（只放进本次启动的环境变量）
goto start
:notoken
echo [!] 没有 OneBot token：AgentSoul 照常启动，但 QQ 连不上。用法见本文件开头。
:start
rem 第二轮复核修：不能把 %ROOT% 写在 if ( … ) 块里 —— 安装路径带 ")"（"…-portable (1)"、"C:\Program Files (x86)"）时
rem cmd 解析这一块就报错、整个脚本中止，AgentSoul 根本起不来。改成跳转 + 标签。
if not exist "%ROOT%\AgentSoul.exe" goto noexe
rem AgentSoul 是单实例：已经在运行时这一步只会把旧窗口叫到前面，token 带不进去 —— 先退出再用本脚本启动
start "" "%ROOT%\AgentSoul.exe"
endlocal
exit /b 0
:noexe
echo [x] 找不到 AgentSoul.exe（按安装目录结构找的："%ROOT%"）
endlocal
exit /b 1

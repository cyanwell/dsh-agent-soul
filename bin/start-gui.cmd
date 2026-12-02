@echo off
chcp 65001 >nul
if "%AGENT_SOUL_PORT%"=="" set AGENT_SOUL_PORT=7310
if "%AGENT_SOUL_DATA%"=="" set "AGENT_SOUL_DATA=%~dp0..\data"
cd /d "%~dp0.."
if "%NODE_EXE%"=="" set "NODE_EXE=node"
"%NODE_EXE%" src\index.mjs >> "%AGENT_SOUL_DATA%\gui.log" 2>&1

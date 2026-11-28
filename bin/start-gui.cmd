@echo off
chcp 65001 >nul
set AGENT_SOUL_PORT=7310
set "AGENT_SOUL_DATA=<AgentSoulInstallDir>\data"
cd /d "<RepoRoot>"
"<DshHome>\node.exe" src\index.mjs >> "data\gui.log" 2>&1

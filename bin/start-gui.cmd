@echo off
chcp 65001 >nul
set AGENT_SOUL_PORT=7310
set "AGENT_SOUL_DATA=C:\Users\pc\Desktop\deepseek harness\agent soul\data"
cd /d "D:\AI\agent-soul"
"D:\AI\dsh\node.exe" src\index.mjs >> "data\gui.log" 2>&1

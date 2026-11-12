@echo off
set AGENT_SOUL_PORT=7310
cd /d <RepoRoot>
"<USER_HOME>\AppData\Local\Programs\DeepSeek Harness\resources\runtime\primary-runtime\dependencies\node\bin\node.exe" src\index.mjs >> data\gui.log 2>&1

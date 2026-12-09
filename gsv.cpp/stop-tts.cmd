@echo off
setlocal DisableDelayedExpansion
set "NODE=%~dp0runtime\node\node.exe"
if not exist "%NODE%" set "NODE=%~dp0..\runtime\node\node.exe"
if not exist "%NODE%" (
  echo Bundled Node missing: "%NODE%" 1>&2
  exit /b 1
)
"%NODE%" "%~dp0tts-proxy.mjs" --stop %*
exit /b %errorlevel%

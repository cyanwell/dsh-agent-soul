@echo off
setlocal
cd /d "%~dp0"
set "py=python.exe"
if exist "%CD%\.venv\Scripts\python.exe" set "py=%CD%\.venv\Scripts\python.exe"
if defined CANVAS_PYTHONW for %%P in ("%CANVAS_PYTHONW%") do set "py=%%~dpPpython.exe"
"%py%" -I -B -X utf8 "app\soul_pair.py"
set "rc=%ERRORLEVEL%"
if /i not "%~1"=="--quiet" pause
exit /b %rc%

@echo off
setlocal
cd /d "%~dp0"
if defined CANVAS_PYTHONW (
  echo This script uses a private .venv. Clear CANVAS_PYTHONW or install dependencies manually.
  goto :error
)
if exist ".venv\Scripts\python.exe" goto :install
if exist ".venv" (
  echo Existing .venv is incomplete. Select another extraction folder.
  goto :error
)
where.exe py.exe >nul 2>nul
if errorlevel 1 goto :python
py.exe -3.11 -I -B -c "import sys; assert sys.maxsize>2**32" >nul 2>nul
if errorlevel 1 goto :python
py.exe -3.11 -I -B -m venv --copies ".venv"
if errorlevel 1 goto :error
goto :install
:python
python.exe -I -B -c "import sys; assert sys.version_info[:2]==(3,11) and sys.maxsize>2**32" >nul 2>nul
if errorlevel 1 (
  echo Please install Python 3.11 x64 and add it to PATH.
  goto :error
)
python.exe -I -B -m venv --copies ".venv"
if errorlevel 1 goto :error
:install
if not exist ".venv\pyvenv.cfg" goto :error
".venv\Scripts\python.exe" -I -B -c "import sys; assert sys.prefix != sys.base_prefix and sys.version_info[:2]==(3,11) and sys.maxsize>2**32"
if errorlevel 1 goto :error
".venv\Scripts\python.exe" -I -B -m pip --isolated install --disable-pip-version-check --only-binary=:all: -r requirements.txt
if errorlevel 1 goto :error
".venv\Scripts\python.exe" -I -B -m pip --isolated check
if errorlevel 1 goto :error
call check.cmd --quiet
if errorlevel 1 goto :error
echo Ready. Start DesktopCanvas.exe or practice.cmd.
if /i not "%~1"=="--quiet" pause
exit /b 0
:error
echo Setup failed. See README.md.
if /i not "%~1"=="--quiet" pause
exit /b 1

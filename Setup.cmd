@echo off
setlocal
set "ROOT=%~dp0"
set "PIP_NO_CACHE_DIR=1"
if not exist "%ROOT%.venv\Scripts\python.exe" (
    py -3.12 -m venv "%ROOT%.venv" || goto fail
)
"%ROOT%.venv\Scripts\python.exe" -m pip install --only-binary=:all: --no-binary=odfpy -r "%ROOT%requirements.txt" || goto fail
call "%ROOT%bin\file-convert.cmd" doctor || goto fail
if /i "%~1"=="--cli-only" exit /b 0
call "%ROOT%Build App.cmd" || goto fail
exit /b 0
:fail
echo Setup failed. Check the messages above.
exit /b 1

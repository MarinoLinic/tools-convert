@echo off
setlocal
set "ROOT=%~dp0.."
set "PYTHONUTF8=1"
if exist "%ROOT%\.venv\Scripts\python.exe" (
    "%ROOT%\.venv\Scripts\python.exe" "%ROOT%\run.py" %*
) else (
    py -3.12 "%ROOT%\run.py" %*
)
exit /b %errorlevel%

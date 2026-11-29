@echo off
setlocal
set "APP=%~dp0.local\app\File Convert\File Convert.exe"
if not exist "%APP%" (
    echo Run Setup.cmd first.
    pause
    exit /b 1
)
start "" "%APP%" %*

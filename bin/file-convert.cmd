@echo off
setlocal
set "CONVERT=%LOCALAPPDATA%\Programs\File Convert\file-convert.exe"
if not exist "%CONVERT%" (
    echo File Convert is not installed. Run install-desktop.ps1 from the project checkout. 1>&2
    exit /b 2
)
if "%~1"=="" (
    "%CONVERT%" --help
) else (
    "%CONVERT%" %*
)
exit /b %errorlevel%

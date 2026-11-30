@echo off
setlocal
pushd "%~dp0" || exit /b 1

set "CARGO_EXE=cargo.exe"
where cargo.exe >nul 2>nul
if errorlevel 1 (
    if exist "%USERPROFILE%\.cargo\bin\cargo.exe" (
        set "CARGO_EXE=%USERPROFILE%\.cargo\bin\cargo.exe"
    ) else (
        echo Cargo was not found. Install Rust from https://rustup.rs and try again.
        if "%~1"=="" pause
        popd
        exit /b 1
    )
)

if not defined CARGO_TARGET_DIR set "CARGO_TARGET_DIR=%LOCALAPPDATA%\FileConvert\cargo-target"
if not defined CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER (
    where gcc.exe >nul 2>nul
    if errorlevel 1 if exist "%SystemDrive%\msys64\mingw64\bin\gcc.exe" (
        set "PATH=%SystemDrive%\msys64\mingw64\bin;%PATH%"
        set "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=%SystemDrive%\msys64\mingw64\bin\gcc.exe"
    )
)

"%CARGO_EXE%" run --locked --release -- %*
set "RESULT=%ERRORLEVEL%"
popd
if not "%RESULT%"=="0" if "%~1"=="" pause
exit /b %RESULT%

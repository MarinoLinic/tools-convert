@echo off
setlocal
set "ROOT=%~dp0"
set "PY=%ROOT%.venv\Scripts\python.exe"
if not exist "%PY%" (
    echo Run Setup.cmd first.
    exit /b 1
)
set "PIP_NO_CACHE_DIR=1"
"%PY%" -m pip install --only-binary=:all: -r "%ROOT%requirements-build.txt" || exit /b 1
pushd "%ROOT%" || exit /b 1
"%PY%" -m PyInstaller --noconfirm --onedir --windowed --name "File Convert" ^
    --icon "%ROOT%icon.ico" --version-file "%ROOT%scripts\windows-version.txt" ^
    --manifest "%ROOT%scripts\windows-manifest.xml" ^
    --distpath .local\app --workpath .local\build --specpath .local ^
    --add-data "%ROOT%icon.ico:." --add-data "%ROOT%wordmark.png:." --add-data "%ROOT%LICENSE:." ^
    --collect-data tkinterdnd2 ^
    --add-binary "%ROOT%.venv\Lib\site-packages\pypandoc\files\pandoc.exe:pypandoc/files" ^
    --hidden-import pypandoc --collect-all pypdfium2 --collect-all pypdfium2_raw ^
    "%ROOT%scripts\start_app.py"
set "BUILD_STATUS=%errorlevel%"
popd
exit /b %BUILD_STATUS%

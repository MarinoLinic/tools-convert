param(
    [switch]$SkipBuild,
    [string]$PandocExe,
    [string]$PdfiumDll,
    [string]$HeifDirectory
)

$ErrorActionPreference = 'Stop'
if ($env:OS -ne 'Windows_NT') { throw 'This installer is for Windows.' }

$previousTarget = $env:CARGO_TARGET_DIR
$previousPath = $env:PATH
Push-Location -LiteralPath $PSScriptRoot
try {
    $target = if ($previousTarget) {
        [IO.Path]::GetFullPath($previousTarget)
    } else {
        Join-Path $env:LOCALAPPDATA 'FileConvert\cargo-target'
    }
    if (-not $SkipBuild) {
        $cargo = Get-Command cargo.exe -ErrorAction SilentlyContinue
        $cargoExe = if ($cargo) { $cargo.Source } else {
            Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
        }
        if (-not (Test-Path -LiteralPath $cargoExe -PathType Leaf)) {
            throw 'Install Rust with rustup before running desktop setup.'
        }
        $env:CARGO_TARGET_DIR = $target
        $mingw = Join-Path $env:SystemDrive 'msys64\mingw64\bin'
        if (-not (Get-Command gcc.exe -ErrorAction SilentlyContinue) -and
            (Test-Path -LiteralPath (Join-Path $mingw 'gcc.exe') -PathType Leaf)) {
            $env:PATH = "$mingw;$env:PATH"
        }
        & $cargoExe build --locked --release --bin file-convert-desktop
        if ($LASTEXITCODE -ne 0) { throw 'Desktop build failed. Any installed copy was preserved.' }
        & $cargoExe build --locked --release --no-default-features --bin file-convert
        if ($LASTEXITCODE -ne 0) { throw 'CLI build failed. Any installed copy was preserved.' }
    }
} finally {
    Pop-Location
    $env:PATH = $previousPath
    $env:CARGO_TARGET_DIR = $previousTarget
}

$source = Join-Path $target 'release\file-convert-desktop.exe'
$cliSource = Join-Path $target 'release\file-convert.exe'
if (-not (Test-Path -LiteralPath $source -PathType Leaf) -or
    -not (Test-Path -LiteralPath $cliSource -PathType Leaf)) {
    throw 'The Rust desktop or CLI executable is missing. Run setup without -SkipBuild.'
}

$installDir = Join-Path $env:LOCALAPPDATA 'Programs\File Convert'
New-Item -ItemType Directory -Path $installDir -Force | Out-Null
$exe = Join-Path $installDir 'File Convert.exe'
function Publish-File([string]$path, [string]$destination) {
    $staged = "$destination.$([guid]::NewGuid().ToString('N')).new"
    Copy-Item -LiteralPath $path -Destination $staged
    if (Test-Path -LiteralPath $destination -PathType Leaf) {
        [IO.File]::Replace($staged, $destination, [NullString]::Value)
    } else {
        [IO.File]::Move($staged, $destination)
    }
}

# Reuse installed native engines from earlier versions, when available. An
# engine is a standalone executable or library. Setup never launches Python.
$legacyLibraries = Join-Path $PSScriptRoot '.venv\Lib\site-packages'
$engines = Join-Path $installDir 'engines'
function Install-EngineFile([string]$path, [string]$destination) {
    if (-not $path -or -not (Test-Path -LiteralPath $path -PathType Leaf) -or
        (Test-Path -LiteralPath $destination -PathType Leaf)) { return }
    $path = (Resolve-Path -LiteralPath $path).Path
    New-Item -ItemType Directory -Path (Split-Path -Parent $destination) -Force | Out-Null
    try {
        New-Item -ItemType HardLink -Path $destination -Target $path -ErrorAction Stop | Out-Null
    } catch {
        Publish-File $path $destination
    }
}
$pandoc = if ($PandocExe) { $PandocExe } else { Join-Path $legacyLibraries 'pypandoc\files\pandoc.exe' }
$pdfium = if ($PdfiumDll) { $PdfiumDll } else { Join-Path $legacyLibraries 'pypdfium2_raw\pdfium.dll' }
Install-EngineFile $pandoc (Join-Path $engines 'pandoc.exe')
Install-EngineFile $pdfium (Join-Path $engines 'pdfium.dll')
if ($pandoc) {
    $pandocDirectory = Split-Path -Parent $pandoc
    if ($pandocDirectory) {
        Install-EngineFile (Join-Path $pandocDirectory 'COPYRIGHT.txt') (Join-Path $engines 'pandoc-copyright.txt')
    }
}
if ($HeifDirectory) {
    $heifLibraries = Get-ChildItem -LiteralPath $HeifDirectory -Filter '*.dll' -File
} elseif (Test-Path -LiteralPath $legacyLibraries -PathType Container) {
    $heifLibraries = Get-ChildItem -LiteralPath $legacyLibraries -Filter '*.dll' -File |
        Where-Object { $_.Name -match '^lib(heif|de265|gcc|stdc\+\+|winpthread|x265)(-|\.|_)' }
}
foreach ($library in $heifLibraries) {
    Install-EngineFile $library.FullName (Join-Path $engines ('heif\' + $library.Name))
    if ($library.Name -match '^libheif(-|\.|_)' -and $library.Name -ne 'libheif.dll') {
        Install-EngineFile $library.FullName (Join-Path $engines 'heif\libheif.dll')
    }
}


if (Test-Path -LiteralPath $legacyLibraries -PathType Container) {
    $sources = Get-ChildItem -LiteralPath $legacyLibraries -Directory |
        Where-Object { $_.Name -match '^(pypdfium2|pillow_heif)-.*\.dist-info$' }
    foreach ($sourcePackage in $sources) {
        $notices = Join-Path $sourcePackage.FullName 'licenses'
        if (Test-Path -LiteralPath $notices -PathType Container) {
            foreach ($notice in (Get-ChildItem -LiteralPath $notices -File -Recurse)) {
                $relative = $notice.FullName.Substring($notices.Length + 1)
                $noticeDir = Join-Path $engines ('licenses\' + $sourcePackage.Name)
                Install-EngineFile $notice.FullName (Join-Path $noticeDir $relative)
            }
        }
    }
}

try {
    Publish-File $source $exe
    Publish-File $cliSource (Join-Path $installDir 'file-convert.exe')
} catch [System.IO.IOException] {
    throw "Could not replace File Convert. Close any running File Convert window and retry setup. $($_.Exception.Message)"
}

$shell = New-Object -ComObject WScript.Shell
function Write-Shortcut([string]$file) {
    $shortcut = $shell.CreateShortcut($file)
    $shortcut.TargetPath = $exe
    $shortcut.Arguments = ''
    $shortcut.WorkingDirectory = $installDir
    $shortcut.IconLocation = "$exe,0"
    $shortcut.Description = 'Open File Convert'
    $shortcut.Save()
}

Write-Shortcut (Join-Path $PSScriptRoot 'File Convert.lnk')
Write-Shortcut (Join-Path ([Environment]::GetFolderPath('Programs')) 'File Convert.lnk')
Write-Shortcut (Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'File Convert.lnk')
$pin = Join-Path $env:APPDATA 'Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\File Convert.lnk'
$previousExe = Join-Path $env:LOCALAPPDATA 'FileConvert\cargo-target\release\file-convert.exe'
if (Test-Path -LiteralPath $pin -PathType Leaf) {
    if ($shell.CreateShortcut($pin).TargetPath -eq $previousExe) {
        Write-Shortcut $pin
    }
}
Write-Output "Installed File Convert: $exe"

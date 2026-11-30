param([switch]$SkipBuild)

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
        if ($LASTEXITCODE -ne 0) { throw 'Build failed. Any installed copy was preserved.' }
    }
} finally {
    Pop-Location
    $env:PATH = $previousPath
    $env:CARGO_TARGET_DIR = $previousTarget
}

$source = Join-Path $target 'release\file-convert-desktop.exe'
if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {
    throw 'The built desktop executable is missing. Run setup without -SkipBuild.'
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

try {
    Publish-File $source $exe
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

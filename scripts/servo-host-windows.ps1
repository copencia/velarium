# Build the experimental Velarium host (host/) on Windows x86-64.
#
# Prerequisites (preinstalled on GitHub's windows-latest image; see
# host/README.md): Visual Studio 2022 C++ build tools with a Windows SDK,
# rustup, and LLVM with LIBCLANG_PATH pointing at its bin directory (bindgen
# loads libclang.dll from there).
#
# On Windows the host renders through ANGLE (servo's `no-wgl` feature, as in
# servoshell). The build produces libEGL.dll and libGLESv2.dll in mozangle's
# build directory; this script copies them next to the executable and next to
# the test executables in target\debug\deps, which is what upstream's
# `mach build` does for servoshell (python/servo/build_commands.py).
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$root = Split-Path -Parent $PSScriptRoot
$hostDir = Join-Path $root 'host'
if (-not $env:LIBCLANG_PATH) {
    Write-Warning 'LIBCLANG_PATH is not set; bindgen may not find libclang.dll.'
}

Push-Location $hostDir
try {
    cargo build --locked
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}

$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $hostDir 'target' }
$debugDir = Join-Path $targetDir 'debug'
$buildDir = Join-Path $debugDir 'build'
foreach ($dll in 'libEGL.dll', 'libGLESv2.dll') {
    # There can be more than one mozangle build directory; take the newest.
    $found = Get-ChildItem -Path $buildDir -Filter $dll -Recurse -File |
        Where-Object { $_.FullName -like '*mozangle-*' } |
        Sort-Object LastWriteTime -Descending |
        Select-Object -First 1
    if (-not $found) { throw "$dll was not found under $buildDir" }
    foreach ($dest in $debugDir, (Join-Path $debugDir 'deps')) {
        New-Item -ItemType Directory -Force -Path $dest | Out-Null
        Copy-Item -Force -Path $found.FullName -Destination $dest
    }
    Write-Host "Copied $($found.FullName)"
}
Write-Host "Built: $(Join-Path $debugDir 'velarium-host.exe')"

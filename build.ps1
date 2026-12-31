<#
.SYNOPSIS
Builds Disk Viewer from a clean checkout: the app, or with -Setup its installer.

Needs Blood 0.0.24, Rust (stable, MSVC), the C++ build tools of Visual Studio, a Clang for x86_64-pc-windows-msvc and,
for -Setup, Inno Setup 6.

.EXAMPLE
.\build.ps1             # out\disk-viewer.exe, for development
.\build.ps1 -Release    # out\disk-viewer.exe, to give to people
.\build.ps1 -Setup      # out\setup\Disk-Viewer-Setup-<version>.exe
#>
param(
    [switch]$Release,
    # The installer: implies -Release, and builds disk-viewer-cli.exe too.
    [switch]$Setup,
    # blood.exe, when it is not in BLOOD or in the PATH.
    [string]$Blood,
    # ISCC.exe, when Inno Setup 6 is not installed in its usual place.
    [string]$Iscc
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version 3
$root = $PSScriptRoot
$kit = "$root\vendor\blood-ui-kit"
$out = "$root\out"
$version = '0.0.24'

# blood, cargo and clang write progress to stderr, which is no error: the exit code says.
function Invoke-Native([string]$What, [scriptblock]$Command) {
    $ErrorActionPreference = 'Continue'
    & $Command 2>&1 | ForEach-Object { "$_" } | Write-Host
    if ($LASTEXITCODE -ne 0) { throw "$What ended with $LASTEXITCODE" }
}

$before = $env:PATH, $env:BLOOD_TOOLCHAIN
try {
    # Also for --version: a pin must not switch to another compiler.
    $env:BLOOD_TOOLCHAIN = 'local'

    # ---- Blood ----
    if (-not $Blood) { $Blood = $env:BLOOD }
    if (-not $Blood) { $Blood = 'blood' }
    $found = Get-Command $Blood -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    $said = if ($found) { "$(& $found.Source --version)" } else { '' }
    if ($said -notmatch "^blood $([regex]::Escape($version))(\s|$)") {
        $have = if ($said) { "$($found.Source) is `"$said`"" } else { 'none was found' }
        throw "Disk Viewer is built with Blood $version, and $have. Download it from https://github.com/anomalyco/blood/releases/tag/v$version and pass -Blood <path to blood.exe> or set BLOOD."
    }
    $Blood = $found.Source

    # ---- A Clang for MSVC ----
    # One of MSYS2 or MinGW would make the link fail.
    $clangs = @("$env:ProgramFiles\LLVM\bin\clang.exe")
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    if (Test-Path $vswhere) { $clangs += @(& $vswhere -latest -products * -find 'VC\Tools\Llvm\x64\bin\clang.exe') }
    $clangs += @(Get-Command clang -CommandType Application -All -ErrorAction SilentlyContinue | ForEach-Object Source)
    $clang = $clangs | Where-Object { $_ -and (Test-Path $_) -and "$(& $_ -dumpmachine)" -eq 'x86_64-pc-windows-msvc' } |
        Select-Object -First 1
    if (-not $clang) { throw 'No Clang for x86_64-pc-windows-msvc was found. Install LLVM (https://github.com/llvm/llvm-project/releases) or the Clang tools of Visual Studio.' }
    $env:PATH = "$(Split-Path $clang);$env:PATH"

    # ---- The engine ----
    Push-Location "$root\engine"
    try {
        Invoke-Native 'cargo' { cargo build --release --lib --target-dir "$root\engine\target" }
        if ($Setup) {
            # The command line has to run on a PC without the runtime of Visual C++ (VCRUNTIME140.dll): the same
            # choice of libraries as the kit's tools\release.ps1 makes for the app. Only for its own link, so the
            # static library stays as the app's link wants it.
            $crt = 'libvcruntime.lib', 'libcmt.lib', 'ucrt.lib', '/NODEFAULTLIB:libucrt.lib', '/NODEFAULTLIB:msvcrt.lib', '/NODEFAULTLIB:vcruntime.lib' |
                ForEach-Object { '-C', "link-arg=$_" }
            Invoke-Native 'cargo' { cargo rustc --release --bin disk-viewer-cli --target-dir "$root\engine\target" '--' @crt }
        }
    }
    finally { Pop-Location }
    New-Item -ItemType Directory -Force "$root\app\native\lib", $out | Out-Null
    Copy-Item "$root\engine\target\release\disk_viewer.lib" "$root\app\native\lib\disk_viewer.lib" -Force

    # ---- The app ----
    $app = "$out\disk-viewer.exe"
    Push-Location $root
    try {
        if ($Release -or $Setup) { & "$kit\tools\release.ps1" diskviewer.main $app -Blood $Blood }
        else { Invoke-Native 'blood' { & $Blood build diskviewer.main -o $app } }
    }
    finally { Pop-Location }
    Write-Host "Built $app"

    # ---- The installer ----
    if ($Setup) {
        $stage = "$out\stage"
        if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
        New-Item -ItemType Directory $stage | Out-Null
        Copy-Item $app, "$root\engine\target\release\disk-viewer-cli.exe" $stage
        $give = @{ App = "$root\installer\app.iss"; Script = "$root\installer\setup.iss"; Stage = $stage; Out = "$out\setup"; Blood = $Blood }
        if ($Iscc) { $give.Iscc = $Iscc }
        & "$kit\installer\build.ps1" @give
    }
}
finally { $env:PATH, $env:BLOOD_TOOLCHAIN = $before }

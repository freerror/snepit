<#
.SYNOPSIS
Build the x64 Windows release and portable Desktop ZIP from native PowerShell.
.EXAMPLE
.\scripts\build-windows.ps1 -Test
.EXAMPLE
.\scripts\build-windows.ps1 -SdkRoot D:\tools\ucrt64
.NOTES
SdkRoot is the UCRT64 prefix, not the MSYS2 root. The SDK packages are
mingw-w64-ucrt-x86_64-{rust,gcc,openssl}. No Visual Studio, Microsoft Windows
SDK, Bash, or global PATH edits are needed to build. Node.js 22+ is needed
for -Test and to run the converter, not to build or run the application.
#>
[CmdletBinding()]
param([string]$SdkRoot = 'C:\msys64\ucrt64', [switch]$Test)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root 'target'
$triple = 'x86_64-pc-windows-gnu'
$out = Join-Path $target "$triple\release"
if (!(Test-Path -LiteralPath $SdkRoot -PathType Container)) { throw "UCRT64 SDK not found at $SdkRoot. Install it or specify -SdkRoot." }
$SdkRoot = (Resolve-Path -LiteralPath $SdkRoot).ProviderPath
$bin = Join-Path $SdkRoot 'bin'
foreach ($tool in 'cargo','rustc','gcc','windres','objdump') {
    if (!(Test-Path -LiteralPath "$bin\$tool.exe" -PathType Leaf)) {
        throw "Missing $bin\$tool.exe. Install the UCRT64 Rust, GCC and OpenSSL packages or specify -SdkRoot."
    }
}

# Only ship SDK DLLs actually imported by the binary (including transitive imports).
function Get-RuntimeDlls($exe) {
    $queue = [Collections.Generic.Queue[string]]::new()
    $queue.Enqueue($exe)
    $dlls = @{}
    while ($queue.Count) {
        $file = $queue.Dequeue()
        $headers = & "$bin\objdump.exe" -p $file
        if ($LASTEXITCODE -ne 0 -or !($headers -match 'file format pei-x86-64')) { throw "Not a Windows x64 binary: $file" }
        foreach ($line in $headers) {
            if ($line -notmatch '^\s*DLL Name:\s*(\S+)\s*$') { continue }
            $name = $Matches[1]
            if ($name -like 'msys-*') { throw "Unexpected MSYS runtime: $name" }
            if ($dlls.ContainsKey($name)) { continue }
            $path = Join-Path $bin $name
            if (Test-Path -LiteralPath $path -PathType Leaf) {
                $dlls[$name] = $path
                $queue.Enqueue($path)
            } elseif ($name -notmatch '^(api|ext)-ms-win-' -and !(Test-Path -LiteralPath "$env:SystemRoot\System32\$name")) {
                throw "Cannot locate $name imported by $file"
            }
        }
    }
    $dlls.Values
}

# Keep incompatible Cargo intermediates in separate generations. Source edits
# reuse the same generation; rustc manages incremental sessions within it.
function Get-CacheKey {
    $compiler = & "$bin\rustc.exe" -vV
    if ($LASTEXITCODE) { throw 'Could not identify the Rust compiler' }
    $inputs = @($compiler) + @($SdkRoot, $triple, $env:RUSTFLAGS, $env:CARGO_ENCODED_RUSTFLAGS)
    foreach ($file in 'Cargo.toml','Cargo.lock','.cargo/config.toml',$PSCommandPath) {
        $inputs += (Get-FileHash -LiteralPath $file).Hash
    }
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $digest = $sha.ComputeHash([Text.Encoding]::UTF8.GetBytes(($inputs -join "`n")))
        # A short directory name leaves room for Windows build-script paths.
        return [BitConverter]::ToString($digest, 0, 10).Replace('-', '').ToLowerInvariant()
    } finally { $sha.Dispose() }
}

$oldPath = $env:PATH
$oldBuildDir = $env:CARGO_BUILD_BUILD_DIR
$oldIncremental = $env:CARGO_INCREMENTAL
$lock = $null
$oldSsl = $env:X86_64_PC_WINDOWS_GNU_OPENSSL_DIR
Push-Location -LiteralPath $root
try {
    $env:PATH = "$bin;$oldPath"
    $env:X86_64_PC_WINDOWS_GNU_OPENSSL_DIR = $SdkRoot
    $cache = [IO.Directory]::CreateDirectory((Join-Path $target 'windows-build-cache'))
    # Serialize this script's build/package/prune cycle, including concurrent
    # invocations with different configurations. The OS releases the lock on exit.
    $lock = [IO.File]::Open((Join-Path $cache.FullName 'build.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
    $key = Get-CacheKey
    $env:CARGO_BUILD_BUILD_DIR = Join-Path $cache.FullName $key
    $env:CARGO_INCREMENTAL = '1'
    $flags = @('--locked','--release','--target',$triple,'--target-dir',$target,'--features','desktop')
    & "$bin\cargo.exe" build @flags --bin snepit-desktop --bin snepit --example convert-current
    if ($LASTEXITCODE) { throw "cargo build failed ($LASTEXITCODE)" }
    if ($Test) {
        & "$bin\cargo.exe" test @flags --all-targets
        if ($LASTEXITCODE) { throw "cargo test failed ($LASTEXITCODE)" }
    }

    $desktop = 'snepit-desktop.exe'
    $members = @($desktop)
    foreach ($relative in $desktop,'snepit.exe','examples\convert-current.exe') {
        $exe = Join-Path $out $relative
        foreach ($dll in (Get-RuntimeDlls $exe)) {
            Copy-Item -LiteralPath $dll -Destination (Split-Path $exe) -Force
            if ($relative -eq $desktop) { $members += Split-Path -Leaf $dll }
        }
    }

    # Use Windows' own tar.exe, not a tar that happens to be on PATH. Verify the
    # ZIP before publishing it; a failed package must leave the last good ZIP alone.
    $tar = "$env:SystemRoot\System32\tar.exe"
    $stage = New-Item -ItemType Directory -Path (Join-Path $target ([guid]::NewGuid().ToString()))
    try {
        $zip = Join-Path $stage.FullName 'package.zip'
        $font = 'assets/fonts/IosevkaTermSlab'
        & $tar -a -cf $zip -C $out @members -C $root "$font/LICENSE.md" "$font/README.md"
        if ($LASTEXITCODE) { throw 'Could not create Desktop ZIP' }
        & $tar -xf $zip -C $stage.FullName
        if ($LASTEXITCODE -or (Get-FileHash "$($stage.FullName)/$font/LICENSE.md").Hash -ne (Get-FileHash "$root/$font/LICENSE.md").Hash) { throw 'Invalid packaged font license' }
        Move-Item -LiteralPath $zip -Destination "$target/snepit-windows-x64.zip" -Force
    } finally { Remove-Item -LiteralPath $stage.FullName -Recurse -Force }
    # Only remove obsolete generations in this script's private cache. Never
    # infer age from file timestamps: a fresh Cargo artifact need not be touched.
    foreach ($dir in (Get-ChildItem -LiteralPath $cache.FullName -Directory)) {
        if ($dir.Name -cmatch '^[0-9a-f]{20}$' -and $dir.Name -ne $key -and
            !($dir.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            Remove-Item -LiteralPath $dir.FullName -Recurse -Force
        }
    }
    Write-Host "Built $out\$desktop`n      $out\snepit.exe`n      $out\examples\convert-current.exe`n      $target\snepit-windows-x64.zip"
} finally {
    if ($lock) { $lock.Dispose() }
    Pop-Location
    $env:CARGO_BUILD_BUILD_DIR = $oldBuildDir
    $env:CARGO_INCREMENTAL = $oldIncremental
    $env:PATH = $oldPath
    $env:X86_64_PC_WINDOWS_GNU_OPENSSL_DIR = $oldSsl
}

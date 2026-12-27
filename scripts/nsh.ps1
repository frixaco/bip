#!/usr/bin/env pwsh
# Keep Bip's pinned NSH SDK (v0.11.0) separate from any global NSH installation on Windows.
Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$Version = "0.11.0"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$SdkDir = Join-Path $RepoRoot "target\nsh-$Version"
$NshBin = Join-Path $SdkDir "bin\nsh.exe"

if (-not (Test-Path $NshBin)) {
    $Arch = switch ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()) {
        "X64" { "x86_64" }
        "Arm64" { "arm64" }
        default { throw "Unsupported Windows architecture for NSH ${Version}." }
    }
    New-Item -ItemType Directory -Force -Path $SdkDir | Out-Null
    $Archive = Join-Path $SdkDir "nsh.zip"
    $Url = "https://github.com/longbridge/nsh/releases/download/v$Version/nsh-windows-$Arch.zip"
    Invoke-WebRequest -Uri $Url -OutFile $Archive
    if ($env:BIP_NSH_SHA256) {
        $Actual = (Get-FileHash -Path $Archive -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($Actual -ne $env:BIP_NSH_SHA256.ToLowerInvariant()) {
            Remove-Item -Force $Archive
            throw "NSH SDK SHA-256 mismatch: expected $($env:BIP_NSH_SHA256), got $Actual"
        }
    }
    $ExtractDir = Join-Path $SdkDir "_extract"
    if (Test-Path $ExtractDir) { Remove-Item -Recurse -Force $ExtractDir }
    Expand-Archive -Path $Archive -DestinationPath $ExtractDir -Force
    $Inner = Get-ChildItem -Path $ExtractDir -Directory | Select-Object -First 1
    $Source = if ($Inner -and (Test-Path (Join-Path $Inner.FullName "bin\nsh.exe"))) {
        $Inner.FullName
    } else {
        $ExtractDir
    }
    Copy-Item -Path (Join-Path $Source "*") -Destination $SdkDir -Recurse -Force
    Remove-Item -Recurse -Force $ExtractDir, $Archive
}

$Subcommand = if ($args.Count -gt 0) { $args[0] } else { "" }

if ($Subcommand -eq "run") {
    $DevRoot = Join-Path $RepoRoot "target\dev-profile"
    $DevConfig = Join-Path $DevRoot "config"
    $DevData = Join-Path $DevRoot "data"
    New-Item -ItemType Directory -Force -Path $DevConfig, $DevData | Out-Null
    if (-not $env:BIP_CONFIG_DIR) { $env:BIP_CONFIG_DIR = $DevConfig }
    if (-not $env:BIP_DATA_DIR) { $env:BIP_DATA_DIR = $DevData }
    if (-not $env:BIP_BUNDLED_EXTENSIONS_DIR) {
        $env:BIP_BUNDLED_EXTENSIONS_DIR = Join-Path $RepoRoot "extensions"
    }
    & $NshBin @args
    exit $LASTEXITCODE
}

if ($Subcommand -eq "test") {
    $Profile = Join-Path ([System.IO.Path]::GetTempPath()) ("bip-test-" + [System.Guid]::NewGuid().ToString("N"))
    $TestConfig = Join-Path $Profile "config"
    $TestData = Join-Path $Profile "data"
    New-Item -ItemType Directory -Force -Path $TestConfig, $TestData | Out-Null
    $PrevConfig = $env:BIP_CONFIG_DIR
    $PrevData = $env:BIP_DATA_DIR
    $PrevExt = $env:BIP_BUNDLED_EXTENSIONS_DIR
    try {
        if (-not $env:BIP_CONFIG_DIR) { $env:BIP_CONFIG_DIR = $TestConfig }
        if (-not $env:BIP_DATA_DIR) { $env:BIP_DATA_DIR = $TestData }
        if (-not $env:BIP_BUNDLED_EXTENSIONS_DIR) {
            $env:BIP_BUNDLED_EXTENSIONS_DIR = Join-Path $RepoRoot "extensions"
        }
        & $NshBin @args
        $Code = $LASTEXITCODE
    } finally {
        $env:BIP_CONFIG_DIR = $PrevConfig
        $env:BIP_DATA_DIR = $PrevData
        $env:BIP_BUNDLED_EXTENSIONS_DIR = $PrevExt
        if (Test-Path $Profile) { Remove-Item -Recurse -Force $Profile }
    }
    exit $Code
}

& $NshBin @args
exit $LASTEXITCODE

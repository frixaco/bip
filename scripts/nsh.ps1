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
    $ExpectedSha256 = if ($env:BIP_NSH_SHA256) {
        $env:BIP_NSH_SHA256.ToLowerInvariant()
    } else {
        switch ($Arch) {
            "x86_64" { "3872f4cb9644823488c3324f5f98fb683cda577813d0f3163d3d110a228822f6" }
            "arm64"  { "425ea7ea32e07f5eeb23071ad9d3536fe89c641dca3e382cf2bea0f8783706ed" }
        }
    }
    $TargetRoot = Join-Path $RepoRoot "target"
    New-Item -ItemType Directory -Force -Path $TargetRoot | Out-Null
    $StageDir = Join-Path $TargetRoot ("nsh-$Version.tmp." + [System.Guid]::NewGuid().ToString("N").Substring(0, 8))
    New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
    try {
        $Archive = Join-Path $StageDir "nsh.zip"
        $Url = "https://github.com/longbridge/nsh/releases/download/v$Version/nsh-windows-$Arch.zip"
        if (Get-Command curl.exe -ErrorAction SilentlyContinue) {
            & curl.exe -fLsS $Url -o $Archive
            if ($LASTEXITCODE -ne 0) {
                throw "Failed to download NSH SDK from $Url"
            }
        } else {
            $ProgressPreference = "SilentlyContinue"
            Invoke-WebRequest -Uri $Url -OutFile $Archive
        }
        $Actual = (Get-FileHash -Path $Archive -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($Actual -ne $ExpectedSha256) {
            throw "NSH SDK SHA-256 mismatch: expected $ExpectedSha256, got $Actual"
        }
        $ExtractDir = Join-Path $StageDir "_extract"
        Expand-Archive -Path $Archive -DestinationPath $ExtractDir -Force
        $Inner = Get-ChildItem -Path $ExtractDir -Directory | Select-Object -First 1
        $Source = if ($Inner -and (Test-Path (Join-Path $Inner.FullName "bin\nsh.exe"))) {
            $Inner.FullName
        } else {
            $ExtractDir
        }
        if (-not (Test-Path $NshBin)) {
            if (Test-Path $SdkDir) { Remove-Item -Recurse -Force $SdkDir }
            Move-Item -Path $Source -Destination $SdkDir
        }
    } finally {
        if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir -ErrorAction SilentlyContinue }
    }
}

$Subcommand = if ($args.Count -gt 0) { $args[0] } else { "" }

if ($Subcommand -eq "run") {
    $DevRoot = Join-Path $RepoRoot "target\dev-profile"
    $DevConfig = Join-Path $DevRoot "config"
    $DevData = Join-Path $DevRoot "data"
    New-Item -ItemType Directory -Force -Path $DevConfig, $DevData | Out-Null
    $PrevConfig = $env:BIP_CONFIG_DIR
    $PrevData = $env:BIP_DATA_DIR
    $PrevExt = $env:BIP_BUNDLED_EXTENSIONS_DIR
    try {
        if (-not $env:BIP_CONFIG_DIR) { $env:BIP_CONFIG_DIR = $DevConfig }
        if (-not $env:BIP_DATA_DIR) { $env:BIP_DATA_DIR = $DevData }
        if (-not $env:BIP_BUNDLED_EXTENSIONS_DIR) {
            $env:BIP_BUNDLED_EXTENSIONS_DIR = Join-Path $RepoRoot "extensions"
        }
        & $NshBin @args
        $Code = $LASTEXITCODE
    } finally {
        $env:BIP_CONFIG_DIR = $PrevConfig
        $env:BIP_DATA_DIR = $PrevData
        $env:BIP_BUNDLED_EXTENSIONS_DIR = $PrevExt
    }
    exit $Code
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
        if (Test-Path $Profile) { Remove-Item -Recurse -Force $Profile -ErrorAction SilentlyContinue }
    }
    exit $Code
}

& $NshBin @args
exit $LASTEXITCODE

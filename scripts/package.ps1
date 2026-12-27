#!/usr/bin/env pwsh
<#
.SYNOPSIS
    Package Bip for Windows: builds the NSH Windows bundle, compiles release bip.exe CLI,
    adds bundled Extensions/ and ExtensionSDK/, and verifies the output directory.
.EXAMPLE
    pwsh -NoProfile -File .\scripts\package.ps1
    pwsh -NoProfile -File .\scripts\package.ps1 -Archive out
#>
param(
    [switch]$Archive,
    [string]$OutDir = "out"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Push-Location $RepoRoot
try {
    $Meta = Get-Content -Raw (Join-Path $RepoRoot "nsh.json") | ConvertFrom-Json
    $Name = [string]$Meta.name
    $Version = [string]$Meta.version
    $Arch = switch ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()) {
        "X64"   { "x86_64" }
        "Arm64" { "arm64" }
        default { throw "Unsupported Windows architecture" }
    }

    $OutPath = if ([System.IO.Path]::IsPathRooted($OutDir)) { $OutDir } else { Join-Path $RepoRoot $OutDir }
    $DestApp = Join-Path $OutPath $Name
    $ArchiveName = "$Name-$Version-windows-$Arch.zip"
    $DestArchive = Join-Path $OutPath $ArchiveName

    if (Test-Path $DestApp) {
        throw "Choose an output directory without an existing $Name directory ($DestApp)"
    }
    if ($Archive -and (Test-Path $DestArchive)) {
        throw "Choose an output directory without an existing $ArchiveName ($DestArchive)"
    }

    New-Item -ItemType Directory -Force -Path $OutPath | Out-Null
    $Stage = Join-Path $OutPath (".bip." + [System.Guid]::NewGuid().ToString("N").Substring(0, 8))
    New-Item -ItemType Directory -Force -Path $Stage | Out-Null

    try {
        Write-Host "Packaging NSH Windows app ($Name $Version)..."
        & pwsh -NoProfile -File (Join-Path $RepoRoot "scripts\nsh.ps1") package --target windows -o $Stage
        if ($LASTEXITCODE -ne 0) {
            throw "nsh package --target windows failed with exit code $LASTEXITCODE"
        }

        # NSH writes a folder named $Name (or <name>-windows-<arch>); locate the directory containing <Name>.exe.
        $ExeFile = Get-ChildItem -Path $Stage -Recurse -File -Filter "$Name.exe" | Select-Object -First 1
        if (-not $ExeFile) {
            throw "Could not find $Name.exe inside NSH package output ($Stage)"
        }
        $AppDir = $ExeFile.Directory.FullName

        Write-Host "Building release bip-cli helper..."
        & cargo build --locked --release -p bip-cli
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release -p bip-cli failed with exit code $LASTEXITCODE"
        }
        $TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $RepoRoot "target" }
        $CliExe = Join-Path $TargetDir "release\bip.exe"
        if (-not (Test-Path $CliExe)) {
            throw "Expected release CLI binary at $CliExe"
        }

        # Keep bip.exe in bin\ so it never collides with case-insensitive Bip.exe on NTFS.
        $BinDir = Join-Path $AppDir "bin"
        New-Item -ItemType Directory -Force -Path $BinDir | Out-Null
        Copy-Item -Path $CliExe -Destination (Join-Path $BinDir "bip.exe") -Force

        # Bundle Extension SDK (matching macOS Contents/Resources/ExtensionSDK).
        $SdkDir = Join-Path $AppDir "ExtensionSDK"
        New-Item -ItemType Directory -Force -Path (Join-Path $SdkDir "types") | Out-Null
        if (Test-Path (Join-Path $RepoRoot ".nsh\types\nsh")) {
            Copy-Item -Path (Join-Path $RepoRoot ".nsh\types\nsh") -Destination (Join-Path $SdkDir "types\nsh") -Recurse -Force
        }
        if (Test-Path (Join-Path $RepoRoot ".nsh\tsconfig.json")) {
            Copy-Item -Path (Join-Path $RepoRoot ".nsh\tsconfig.json") -Destination (Join-Path $SdkDir "tsconfig.json") -Force
        }
        Copy-Item -Path (Join-Path $RepoRoot "packages\api\index.tsx") -Destination (Join-Path $SdkDir "index.tsx") -Force

        # Bundle first-party extensions next to Bip.exe (read by bundled_root_from_exe).
        $BundledExt = Join-Path $AppDir "Extensions"
        foreach ($Ext in @("ai-usage", "amp")) {
            $SrcExt = Join-Path $RepoRoot "extensions\$Ext"
            $DstExt = Join-Path $BundledExt $Ext
            New-Item -ItemType Directory -Force -Path $DstExt | Out-Null
            Copy-Item -Path (Join-Path $SrcExt "extension.toml") -Destination (Join-Path $DstExt "extension.toml") -Force
            Copy-Item -Path (Join-Path $SrcExt "src") -Destination (Join-Path $DstExt "src") -Recurse -Force
            Get-ChildItem -Path $DstExt -Recurse -Force -Include ".DS_Store", "node_modules" |
                Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
        }

        # Verify final layout before moving to output directory.
        foreach ($Required in @(
            (Join-Path $AppDir "$Name.exe"),
            (Join-Path $AppDir "bin\bip.exe"),
            (Join-Path $AppDir "Extensions\ai-usage\extension.toml"),
            (Join-Path $AppDir "Extensions\amp\extension.toml"),
            (Join-Path $AppDir "ExtensionSDK\index.tsx")
        )) {
            if (-not (Test-Path $Required)) {
                throw "Package verification failed: missing $Required"
            }
        }

        Move-Item -Path $AppDir -Destination $DestApp
        if ($Archive) {
            Compress-Archive -Path $DestApp -DestinationPath $DestArchive -Force
            Write-Host "Created Windows package archive: $DestArchive"
        }
        Write-Host "Packaged Windows app: $DestApp"
    } finally {
        if (Test-Path $Stage) {
            Remove-Item -Recurse -Force $Stage -ErrorAction SilentlyContinue
        }
    }
} finally {
    Pop-Location
}

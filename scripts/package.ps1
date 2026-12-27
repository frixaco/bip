#!/usr/bin/env pwsh
<#
.SYNOPSIS
    Package Bip for Windows: builds the NSH Windows bundle, compiles release bip.exe CLI,
    adds bundled Extensions/, ExtensionSDK/, and LICENSE, optionally signs binaries,
    and optionally produces a portable .zip archive and/or Inno Setup installer (.exe).
.EXAMPLE
    pwsh -NoProfile -File .\scripts\package.ps1 -Force
    pwsh -NoProfile -File .\scripts\package.ps1 -Installer -Archive -Force -OutDir out
#>
param(
    [switch]$Archive,
    [switch]$Installer,
    [switch]$Force,
    [string]$OutDir = "out"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

function Find-Iscc {
    $candidates = @()
    if ($env:ISCC) { $candidates += $env:ISCC }
    $cmd = Get-Command "ISCC.exe" -ErrorAction SilentlyContinue
    if ($cmd) { $candidates += $cmd.Source }
    $candidates += @(
        (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe"),
        "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
        "C:\Program Files\Inno Setup 6\ISCC.exe"
    )
    foreach ($candidate in $candidates) {
        if ($candidate -and (Test-Path $candidate)) {
            return $candidate
        }
    }
    throw "Inno Setup 6 (ISCC.exe) not found. Install it with: winget install --exact --id JRSoftware.InnoSetup"
}

function Find-SignTool {
    $cmd = Get-Command "signtool.exe" -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $kitArchs = if ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString() -eq "Arm64") {
        @("arm64", "x64")
    } else {
        @("x64", "arm64")
    }
    foreach ($kitArch in $kitArchs) {
        $kits = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\$kitArch\signtool.exe" -ErrorAction SilentlyContinue |
            Where-Object {
                $parsed = $null
                [version]::TryParse($_.Directory.Parent.Name, [ref]$parsed)
            } |
            Sort-Object { [version]$_.Directory.Parent.Name } -Descending |
            Select-Object -First 1
        if ($kits) { return $kits.FullName }
    }
    throw "signtool.exe not found in PATH or Windows 10/11 SDK."
}

function Invoke-CodeSign {
    param([string]$FilePath)

    if (-not $env:BIP_SIGN_THUMBPRINT -and -not $env:BIP_SIGN_CERT) {
        return
    }
    $signtool = Find-SignTool
    $timestamp = if ($env:BIP_SIGN_TIMESTAMP) { $env:BIP_SIGN_TIMESTAMP } else { "https://timestamp.digicert.com" }
    $signArgs = @("sign", "/fd", "SHA256", "/tr", $timestamp, "/td", "SHA256")
    # Prefer BIP_SIGN_THUMBPRINT (Windows certificate store) over passing a PFX password on the CLI.
    if ($env:BIP_SIGN_THUMBPRINT) {
        $signArgs += @("/sha1", $env:BIP_SIGN_THUMBPRINT)
    } elseif ($env:BIP_SIGN_CERT) {
        $signArgs += @("/f", $env:BIP_SIGN_CERT)
        if ($env:BIP_SIGN_PASSWORD) {
            Write-Warning "Passing BIP_SIGN_PASSWORD to signtool /p exposes the password in process arguments; prefer BIP_SIGN_THUMBPRINT with the Windows certificate store."
            $signArgs += @("/p", $env:BIP_SIGN_PASSWORD)
        }
    }
    $signArgs += $FilePath
    Write-Host "Signing $FilePath..."
    & $signtool @signArgs
    if ($LASTEXITCODE -ne 0) {
        throw "signtool failed for $FilePath with exit code $LASTEXITCODE"
    }
}

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Push-Location $RepoRoot
try {
    $Meta = Get-Content -Raw (Join-Path $RepoRoot "nsh.json") | ConvertFrom-Json
    $Name = [string]$Meta.name
    $AppId = [string]$Meta.id
    $Version = [string]$Meta.version
    $Build = if ($Meta.PSObject.Properties.Name -contains "build" -and $Meta.build) { [string]$Meta.build } else { "1" }
    $Arch = switch ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()) {
        "X64"   { "x86_64" }
        "Arm64" { "arm64" }
        default { throw "Unsupported Windows architecture" }
    }

    $OutPath = if ([System.IO.Path]::IsPathRooted($OutDir)) { $OutDir } else { Join-Path $RepoRoot $OutDir }
    $DestApp = Join-Path $OutPath $Name
    $ArchiveName = "$Name-$Version-windows-$Arch.zip"
    $DestArchive = Join-Path $OutPath $ArchiveName
    $InstallerBase = "$Name-$Version-windows-$Arch-setup"
    $DestInstaller = Join-Path $OutPath "$InstallerBase.exe"

    $IsccExe = if ($Installer) { Find-Iscc } else { $null }

    foreach ($existing in @(
        @{ Path = $DestApp; Active = $true; Label = "$Name directory" },
        @{ Path = $DestArchive; Active = [bool]$Archive; Label = $ArchiveName },
        @{ Path = $DestInstaller; Active = [bool]$Installer; Label = "$InstallerBase.exe" }
    )) {
        if ($existing.Active -and (Test-Path $existing.Path)) {
            if ($Force) {
                Remove-Item -Recurse -Force $existing.Path
            } else {
                throw "Choose an output directory without an existing $($existing.Label) ($($existing.Path)), or pass -Force"
            }
        }
    }

    New-Item -ItemType Directory -Force -Path $OutPath | Out-Null
    $Stage = Join-Path $OutPath (".bip." + [System.Guid]::NewGuid().ToString("N").Substring(0, 8))
    New-Item -ItemType Directory -Force -Path $Stage | Out-Null

    try {
        # NSH only hashes ext/bip-native; clear its host build stamps so Cargo always links
        # fresh crates/bip-core, crates/bip-platform, and crates/bip-calc changes (incremental).
        Get-ChildItem -Path (Join-Path $RepoRoot ".nsh\rust\.built") -Filter "*windows-host*" -ErrorAction SilentlyContinue |
            Remove-Item -Force -ErrorAction SilentlyContinue

        Write-Host "Packaging NSH Windows app ($Name $Version build $Build, $Arch)..."
        $PowerShellExe = (Get-Process -Id $PID).Path
        & $PowerShellExe -NoProfile -File (Join-Path $RepoRoot "scripts\nsh.ps1") package --target windows -o $Stage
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

        # Bundle LICENSE alongside binaries.
        $LicensePath = Join-Path $RepoRoot "LICENSE"
        if (Test-Path $LicensePath) {
            Copy-Item -Path $LicensePath -Destination (Join-Path $AppDir "LICENSE") -Force
        }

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
        $ExtensionManifests = @(
            Get-ChildItem -Path (Join-Path $RepoRoot "extensions\*\extension.toml") -File -ErrorAction SilentlyContinue |
                Sort-Object { $_.Directory.Name }
        )
        if ($ExtensionManifests.Count -eq 0) {
            throw "No bundled extensions found under extensions\*\extension.toml"
        }
        $BundledExt = Join-Path $AppDir "Extensions"
        foreach ($Manifest in $ExtensionManifests) {
            $SrcExt = $Manifest.Directory.FullName
            $Ext = $Manifest.Directory.Name
            $DstExt = Join-Path $BundledExt $Ext
            New-Item -ItemType Directory -Force -Path $DstExt | Out-Null
            Copy-Item -Path $Manifest.FullName -Destination (Join-Path $DstExt "extension.toml") -Force
            Copy-Item -Path (Join-Path $SrcExt "src") -Destination (Join-Path $DstExt "src") -Recurse -Force
            Get-ChildItem -Path $DstExt -Recurse -Force -Include ".DS_Store", "node_modules" |
                Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
        }

        # Optional Authenticode signing of packaged binaries.
        Invoke-CodeSign (Join-Path $AppDir "$Name.exe")
        Invoke-CodeSign (Join-Path $AppDir "bin\bip.exe")

        # Verify final layout before moving to output directory.
        $IconPath = Join-Path $AppDir "nsh\icon.ico"
        $RequiredPaths = @(
            (Join-Path $AppDir "$Name.exe"),
            (Join-Path $AppDir "bin\bip.exe"),
            $IconPath,
            (Join-Path $AppDir "LICENSE"),
            (Join-Path $AppDir "ExtensionSDK\index.tsx")
        )
        foreach ($Manifest in $ExtensionManifests) {
            $Ext = $Manifest.Directory.Name
            $RequiredPaths += (Join-Path $AppDir "Extensions\$Ext\extension.toml")
            $RequiredPaths += (Join-Path $AppDir "Extensions\$Ext\src")
        }
        foreach ($Required in $RequiredPaths) {
            if (-not (Test-Path $Required)) {
                throw "Package verification failed: missing $Required"
            }
        }

        Move-Item -Path $AppDir -Destination $DestApp
        Write-Host "Packaged Windows app: $DestApp"

        if ($Archive) {
            Compress-Archive -Path $DestApp -DestinationPath $DestArchive -Force
            Write-Host "Created Windows package archive: $DestArchive"
        }

        if ($Installer) {
            $IssPath = Join-Path $RepoRoot "packaging\windows\bip.iss"
            if (-not (Test-Path $IssPath)) {
                throw "Missing Inno Setup script at $IssPath"
            }
            $DestIconPath = Join-Path $DestApp "nsh\icon.ico"
            Write-Host "Building Windows installer with Inno Setup ($IsccExe)..."
            & $IsccExe `
                "/DAppName=$Name" `
                "/DAppId=$AppId" `
                "/DAppVersion=$Version" `
                "/DAppBuild=$Build" `
                "/DAppArch=$Arch" `
                "/DSourceDir=$DestApp" `
                "/DOutputDir=$OutPath" `
                "/DOutputBaseFilename=$InstallerBase" `
                "/DIconFile=$DestIconPath" `
                "/DLicenseFile=$LicensePath" `
                $IssPath
            if ($LASTEXITCODE -ne 0) {
                throw "ISCC.exe failed with exit code $LASTEXITCODE"
            }
            if (-not (Test-Path $DestInstaller)) {
                throw "Expected Windows installer at $DestInstaller"
            }
            Invoke-CodeSign $DestInstaller
            Write-Host "Created Windows installer: $DestInstaller"
        }
    } finally {
        if (Test-Path $Stage) {
            Remove-Item -Recurse -Force $Stage -ErrorAction SilentlyContinue
        }
    }
} finally {
    Pop-Location
}

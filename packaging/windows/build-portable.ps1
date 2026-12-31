param(
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"

# Build a portable Windows zip for Tuxcriba.
# Run from the repository root in PowerShell:
#   powershell -ExecutionPolicy Bypass -File packaging\windows\build-portable.ps1
#
# Outputs:
#   dist\tuxcriba-<version>-windows-x86_64\tuxcriba.exe
#   dist\tuxcriba-<version>-windows-x86_64.zip
#   dist\tuxcriba-<version>-windows-x86_64.zip.sha256

$RootDir = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
Set-Location $RootDir

$cargoToml = Get-Content -Raw -Path (Join-Path $RootDir "Cargo.toml")
$versionMatch = [regex]::Match($cargoToml, '(?ms)^\[workspace\.package\].*?^version\s*=\s*"([^"]+)"')
if (-not $versionMatch.Success) {
    throw "Could not read workspace.package.version from Cargo.toml"
}
$Version = $versionMatch.Groups[1].Value

$DistDir = Join-Path $RootDir "dist"
$StageName = "tuxcriba-$Version-windows-x86_64"
$StageDir = Join-Path $DistDir $StageName
$ZipPath = Join-Path $DistDir ($StageName + ".zip")
$HashPath = $ZipPath + ".sha256"

if (-not $SkipBuild) {
    cargo build --release -p tuxcriba-cli
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed with exit code $LASTEXITCODE"
    }
}

$ExePath = Join-Path $RootDir "target\release\tuxcriba.exe"
if (-not (Test-Path $ExePath)) {
    throw "Missing release binary: $ExePath"
}

if (Test-Path $StageDir) {
    Remove-Item -Recurse -Force $StageDir
}
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

Copy-Item -Path $ExePath -Destination (Join-Path $StageDir "tuxcriba.exe")
Copy-Item -Path (Join-Path $RootDir "README.md") -Destination (Join-Path $StageDir "README.md")
Copy-Item -Path (Join-Path $RootDir "assets\icon.ico") -Destination (Join-Path $StageDir "tuxcriba.ico")
Copy-Item -Path (Join-Path $RootDir "assets\icon.png") -Destination (Join-Path $StageDir "tuxcriba.png")

if (Test-Path $ZipPath) {
    Remove-Item -Force $ZipPath
}
Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipPath -Force

$hash = (Get-FileHash -Algorithm SHA256 -Path $ZipPath).Hash.ToLowerInvariant()
$zipLeaf = Split-Path -Leaf $ZipPath
$hashLine = "$hash  $zipLeaf"
[System.IO.File]::WriteAllText($HashPath, $hashLine + "`n", [System.Text.UTF8Encoding]::new($false))

Write-Output "Created $ZipPath"
Write-Output "SHA256  $hashLine"

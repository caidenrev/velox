param(
    [string]$Version = "1.1.0",
    [string]$RuntimeSource = (Join-Path $env:LOCALAPPDATA "Velox\bin"),
    [string]$OutDir = (Join-Path $PSScriptRoot "..\dist")
)

$ErrorActionPreference = "Stop"
$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$ReleaseExe = Join-Path $RepoRoot "target\release\velox.exe"
$UserGuide = Join-Path $RepoRoot "docs\USER_GUIDE.md"

if (-not (Test-Path $ReleaseExe)) {
    throw "Release binary not found at $ReleaseExe. Run cargo build --release --workspace first."
}

Add-Type -AssemblyName System.IO.Compression.FileSystem

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDirResolved = (Resolve-Path $OutDir).Path

function New-ZipFromDir([string]$SourceDir, [string]$ZipPath) {
    if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
    [System.IO.Compression.ZipFile]::CreateFromDirectory(
        $SourceDir,
        $ZipPath,
        [System.IO.Compression.CompressionLevel]::Optimal,
        $true
    )
}

# 1. Package Velox Lite (velox.exe + USER_GUIDE.md)
$LiteStage = Join-Path $OutDirResolved "Velox-v$Version-Lite"
if (Test-Path $LiteStage) { Remove-Item -Recurse -Force $LiteStage }
New-Item -ItemType Directory -Force -Path $LiteStage | Out-Null

Copy-Item -Force $ReleaseExe (Join-Path $LiteStage "velox.exe")
if (Test-Path $UserGuide) {
    Copy-Item -Force $UserGuide (Join-Path $LiteStage "USER_GUIDE.md")
}

$LiteZip = Join-Path $OutDirResolved "Velox-v$Version-Lite-win64.zip"
New-ZipFromDir $LiteStage $LiteZip
$LiteMb = [Math]::Round((Get-Item $LiteZip).Length / 1MB, 2)
Write-Host "[OK] Created $LiteZip ($LiteMb MB)"

# 2. Package Velox Full Portable (velox.exe + portable.flag + PHP + MariaDB, stripped of .pdb/dev bloat)
$PhpSrc = Join-Path $RuntimeSource "php\current"
$MariaSrc = Join-Path $RuntimeSource "mariadb\current"

if ((Test-Path (Join-Path $PhpSrc "php-cgi.exe")) -and (Test-Path (Join-Path $MariaSrc "bin\mariadbd.exe"))) {
    $FullStage = Join-Path $OutDirResolved "Velox-v$Version-Full-Portable"
    if (Test-Path $FullStage) { Remove-Item -Recurse -Force $FullStage }

    $PhpDest = Join-Path $FullStage "velox-data\bin\php\current"
    $MariaDest = Join-Path $FullStage "velox-data\bin\mariadb\current"
    New-Item -ItemType Directory -Force -Path $PhpDest, $MariaDest | Out-Null

    Copy-Item -Force $ReleaseExe (Join-Path $FullStage "velox.exe")
    Set-Content -Path (Join-Path $FullStage "portable.flag") -Value "portable" -NoNewline
    $BrandIco = Join-Path $RepoRoot "assets\brand\velox.ico"
    if (Test-Path $BrandIco) {
        Copy-Item -Force $BrandIco (Join-Path $FullStage "velox.ico")
    }
    if (Test-Path $UserGuide) {
        Copy-Item -Force $UserGuide (Join-Path $FullStage "USER_GUIDE.md")
    }

    # Copy PHP (exclude machine-specific php.ini and dev headers)
    robocopy $PhpSrc $PhpDest /E /NFL /NDL /NJH /NJS /NC /NS /XD dev /XF php.ini *.pdb | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy PHP failed with exit code $LASTEXITCODE" }

    # Copy MariaDB (exclude debug .pdb, C headers, tests, and benchmarks to save ~200+ MB)
    robocopy $MariaSrc $MariaDest /E /NFL /NDL /NJH /NJS /NC /NS /XD include mysql-test sql-bench /XF *.pdb *.lib | Out-Null
    if ($LASTEXITCODE -ge 8) { throw "robocopy MariaDB failed with exit code $LASTEXITCODE" }

    $FullZip = Join-Path $OutDirResolved "Velox-v$Version-Full-Portable-win64.zip"
    New-ZipFromDir $FullStage $FullZip
    $FullMb = [Math]::Round((Get-Item $FullZip).Length / 1MB, 2)
    Write-Host "[OK] Created $FullZip ($FullMb MB)"
} else {
    Write-Warning "PHP or MariaDB runtime not found in $RuntimeSource — skipped Full Portable bundle."
}

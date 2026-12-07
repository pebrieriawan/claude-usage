# Builds the installer: the release exes (through cargo-guard, -j 1), then
# installer\claude-usage.iss with Inno Setup's ISCC.exe and the version from
# Cargo.toml. Result: target\installer\ClaudeUsage-Setup-<version>.exe.
# It only builds; nothing is installed.
#
#   powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1 -SkipBuild
#   powershell -ExecutionPolicy Bypass -File scripts\build-installer.ps1 -Iscc "D:\Inno\ISCC.exe"

param(
    [string]$Iscc,
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

if (-not $Iscc) {
    $candidates = @(
        (Join-Path $env:LOCALAPPDATA 'Programs\Inno Setup 6\ISCC.exe'),
        (Join-Path ${env:ProgramFiles(x86)} 'Inno Setup 6\ISCC.exe'),
        (Join-Path $env:ProgramFiles 'Inno Setup 6\ISCC.exe')
    )
    $Iscc = $candidates | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
}
if (-not $Iscc -or -not (Test-Path $Iscc)) {
    Write-Error 'ISCC.exe (Inno Setup 6) was not found. Install Inno Setup or pass -Iscc <path>.'
    exit 1
}

$line = Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version = "([^"]+)"' | Select-Object -First 1
if (-not $line) {
    Write-Error 'No version in Cargo.toml.'
    exit 1
}
$version = $line.Matches[0].Groups[1].Value

if (-not $SkipBuild) {
    & powershell -ExecutionPolicy Bypass -File (Join-Path $root 'scripts\cargo-guard.ps1') build --release -j 1
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}
foreach ($exe in 'claude-usage.exe', 'claude-usage-bridge.exe') {
    if (-not (Test-Path (Join-Path $root "target\release\$exe"))) {
        Write-Error "target\release\$exe is missing: build first."
        exit 1
    }
}

& $Iscc "/DAppVersion=$version" (Join-Path $root 'installer\claude-usage.iss')
exit $LASTEXITCODE

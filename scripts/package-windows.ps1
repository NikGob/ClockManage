# Build ClockManage_<version>_x64-setup.exe from the release binaries.
# The Android bundle (apk + apk.json) is src-tauri/resources/android, as CI downloads it.
# Needs makensis (NSIS 3).
$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $root

$ver = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches.Groups[1].Value
if (-not $ver) { throw "no version in Cargo.toml" }

$exe = Join-Path $root "target\release\clockmanage-egui.exe"
$guard = Join-Path $root "target\release\cm-guard.exe"
$android = Join-Path $root "src-tauri\resources\android"
foreach ($p in @($exe, $guard, (Join-Path $android "ClockManage-android.apk"), (Join-Path $android "apk.json"))) {
    if (-not (Test-Path $p)) { throw "missing $p" }
}

$stage = Join-Path $root "target\release\bundle\nsis-stage"
$outDir = Join-Path $root "target\release\bundle\nsis"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force -Path "$stage\resources\android" | Out-Null
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
Copy-Item $exe "$stage\clockmanage.exe"
Copy-Item $guard "$stage\cm-guard.exe"
Copy-Item "$android\*" "$stage\resources\android\"

$out = Join-Path $outDir "ClockManage_${ver}_x64-setup.exe"
$makensis = Get-Command makensis -ErrorAction SilentlyContinue
if (-not $makensis) {
    $candidate = "${env:ProgramFiles(x86)}\NSIS\makensis.exe"
    if (Test-Path $candidate) { $makensis = $candidate } else { throw "makensis is not installed" }
} else {
    $makensis = $makensis.Source
}

$stageArg = ($stage -replace '\\', '/')
$outArg = ($out -replace '\\', '/')
# /NOCD: File looks in this folder. Forward slashes in a File path are options, so the names stay relative.
Push-Location $stage
try {
    & $makensis "/NOCD" "/DVER=$ver" "/DSTAGE=$stageArg" "/DOUT=$outArg" (Join-Path $root "scripts\windows\installer.nsi")
} finally {
    Pop-Location
}
if ($LASTEXITCODE -ne 0) { throw "makensis failed: $LASTEXITCODE" }
Write-Output $out

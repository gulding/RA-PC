$ErrorActionPreference = "Stop"

$RootDir = $PSScriptRoot
$RustDir = Join-Path $RootDir "rust"
$AndroidDir = Join-Path $RootDir "android-app"
$JniLibsDir = Join-Path $AndroidDir "app\src\main\jniLibs"

if (-not $env:ANDROID_NDK_HOME) {
    $sdkRoot = if ($env:ANDROID_SDK_ROOT) { $env:ANDROID_SDK_ROOT } elseif ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "$env:LOCALAPPDATA\Android\Sdk" }
    $ndkDir = Get-ChildItem (Join-Path $sdkRoot "ndk") -Directory -ErrorAction SilentlyContinue | Sort-Object Name -Descending | Select-Object -First 1
    if ($ndkDir) {
        $env:ANDROID_NDK_HOME = $ndkDir.FullName
    }
}

Write-Host "==> 1. Running Rust tests & building Windows release binaries..." -ForegroundColor Cyan
Push-Location $RustDir
cargo test --workspace
cargo build --release -p rapc-agent -p rapc-worker

Write-Host "==> 2. Cross-compiling shared Rust Android client core (arm64-v8a & x86_64)..." -ForegroundColor Cyan
$gnuSelfContained = "$env:USERPROFILE\.rustup\toolchains\stable-x86_64-pc-windows-gnu\lib\rustlib\x86_64-pc-windows-gnu\lib\self-contained"
if (Test-Path $gnuSelfContained) {
    $env:LIBRARY_PATH = $gnuSelfContained
}
cargo ndk -t arm64-v8a -t x86_64 -P 26 -o $JniLibsDir build --release -p rapc-client-core
Pop-Location

Write-Host "==> 3. Running Android unit tests & building APK..." -ForegroundColor Cyan
Push-Location $AndroidDir
.\gradlew.bat testDebugUnitTest assembleDebug
Pop-Location

Write-Host "`nBuild complete!" -ForegroundColor Green
Write-Host "  Windows Agent : $RustDir\target\release\rapc-agent.exe"
Write-Host "  Windows Worker: $RustDir\target\release\rapc-worker.exe"
Write-Host "  Android APK   : $AndroidDir\app\build\outputs\apk\debug\app-debug.apk"

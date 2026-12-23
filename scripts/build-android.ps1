$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
Push-Location (Join-Path $root "ui")
try {
    npm run build
} finally {
    Pop-Location
}
& (Join-Path $PSScriptRoot "sync-ui.ps1")

$jniLibs = Join-Path $root "android\app\src\main\jniLibs"
if (Test-Path $jniLibs) {
    Remove-Item -Recurse -Force $jniLibs
}
cargo ndk -t arm64-v8a -t armeabi-v7a -o $jniLibs build --release -p topsap-ffi
if ($LASTEXITCODE -ne 0) {
    throw "cargo ndk 构建失败，请确认已安装 Android NDK 与对应 Rust 目标"
}

Push-Location (Join-Path $root "android")
try {
    if (Test-Path ".\gradlew.bat") {
        .\gradlew.bat assembleDebug
    } else {
        gradle assembleDebug
    }
    if ($LASTEXITCODE -ne 0) {
        throw "Gradle 构建失败"
    }
} finally {
    Pop-Location
}
Write-Host "APK 输出位于 android\app\build\outputs\apk\debug\"

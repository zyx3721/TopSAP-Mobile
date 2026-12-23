$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root "ui\dist"
if (-not (Test-Path $dist)) {
    throw "未找到 ui\dist，请先在 ui 目录执行 npm run build"
}

$targets = @(
    (Join-Path $root "android\app\src\main\assets\ui"),
    (Join-Path $root "ios\TopSAPMobile\Resources\ui"),
    (Join-Path $root "harmony\entry\src\main\resources\rawfile\ui")
)

foreach ($target in $targets) {
    if (Test-Path $target) {
        Remove-Item -Recurse -Force $target
    }
    New-Item -ItemType Directory -Force -Path $target | Out-Null
    Copy-Item -Path (Join-Path $dist "*") -Destination $target -Recurse -Force
    Write-Host "已同步界面产物到 $target"
}

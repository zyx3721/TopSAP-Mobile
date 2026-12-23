param(
    [switch]$Yes
)

$ErrorActionPreference = "Stop"

$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$separator = [IO.Path]::DirectorySeparatorChar
$relativeTargets = @(
    "target",
    "ui/node_modules",
    "ui/dist",
    "android/.gradle",
    "android/app/build",
    "android/local.properties",
    "android/app/src/main/jniLibs",
    "android/app/src/main/assets/ui",
    "ios/build",
    "ios/Pods",
    "ios/TopSAPMobile/Resources/ui",
    "harmony/.hvigor",
    "harmony/oh_modules",
    "harmony/entry/build",
    "harmony/entry/oh_modules",
    "harmony/entry/src/main/resources/rawfile/ui"
)

$targets = New-Object System.Collections.Generic.List[string]
foreach ($relative in $relativeTargets) {
    $candidate = [IO.Path]::GetFullPath((Join-Path $root $relative))
    if (-not $candidate.StartsWith($root + $separator, [StringComparison]::OrdinalIgnoreCase)) {
        throw "拒绝清理项目目录之外的路径：$candidate"
    }
    if (Test-Path -LiteralPath $candidate) {
        $targets.Add($candidate)
    }
}
foreach ($pattern in @("ios/*.xcodeproj", "ios/*.xcworkspace")) {
    Get-ChildItem -Path (Join-Path $root "ios") -Filter (Split-Path $pattern -Leaf) -Force -ErrorAction SilentlyContinue |
        ForEach-Object { $targets.Add($_.FullName) }
}

if ($targets.Count -eq 0) {
    Write-Host "没有需要清理的依赖目录或生成文件"
    exit 0
}

Write-Host "将清理以下依赖目录或生成文件："
foreach ($target in $targets) {
    $relative = $target.Substring($root.Length).TrimStart('\', '/')
    Write-Host "  - $relative"
}

if (-not $Yes) {
    $answer = Read-Host "确认清理？(y/N)"
    if ($answer -notmatch '^(y|yes)$') {
        Write-Host "已取消"
        exit 0
    }
}

foreach ($target in $targets) {
    if (Test-Path -LiteralPath $target) {
        Remove-Item -LiteralPath $target -Recurse -Force
        Write-Host "已清理：$($target.Substring($root.Length).TrimStart('\', '/'))"
    }
}
Write-Host "清理完成"

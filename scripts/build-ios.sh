#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT/ui"
npm run build
cd "$ROOT"
if command -v pwsh >/dev/null 2>&1; then
  pwsh -File scripts/sync-ui.ps1
else
  rm -rf ios/TopSAPMobile/Resources/ui
  mkdir -p ios/TopSAPMobile/Resources/ui
  cp -R ui/dist/. ios/TopSAPMobile/Resources/ui/
fi

cargo build --release --target aarch64-apple-ios -p topsap-ffi
mkdir -p target/ios/Release
cp target/aarch64-apple-ios/release/libtopsap_mobile.a target/ios/Release/libtopsap_mobile.a

if ! command -v xcodegen >/dev/null 2>&1; then
  echo "未找到 xcodegen，请先执行 brew install xcodegen" >&2
  exit 1
fi
cd ios
xcodegen generate
xcodebuild -project TopSAPMobile.xcodeproj -scheme TopSAPMobile -configuration Release -sdk iphoneos CODE_SIGNING_ALLOWED=NO build

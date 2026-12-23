#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT/ui"
npm run build
cd "$ROOT"
if command -v pwsh >/dev/null 2>&1; then
  pwsh -File scripts/sync-ui.ps1
else
  rm -rf harmony/entry/src/main/resources/rawfile/ui
  mkdir -p harmony/entry/src/main/resources/rawfile/ui
  cp -R ui/dist/. harmony/entry/src/main/resources/rawfile/ui/
fi

cargo build --release --target aarch64-unknown-linux-ohos -p topsap-ffi
mkdir -p target/harmony/arm64-v8a
cp target/aarch64-unknown-linux-ohos/release/libtopsap_mobile.a target/harmony/arm64-v8a/libtopsap_mobile.a

cd harmony
if [ -x ./hvigorw ]; then
  ./hvigorw assembleHap --mode module -p product=default
else
  echo "请在 DevEco Studio 中打开 harmony 目录并执行 assembleHap" >&2
  exit 1
fi

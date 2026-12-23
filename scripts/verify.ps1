$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $PSScriptRoot
Push-Location $root
try {
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings -A deprecated
    cargo test --workspace
    python scripts/check_i18n.py
    Push-Location (Join-Path $root "ui")
    try {
        npx tsc --noEmit
        npm test
        npm run build
    } finally {
        Pop-Location
    }
} finally {
    Pop-Location
}

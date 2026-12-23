# TopSAP Mobile

<p><b>Unofficial mobile client for TopSAP / NGVONE SSL VPN</b> — shared Rust core + shared React UI + native Android / iOS / HarmonyOS shells</p>

Refactored from the desktop [TopSAP-Next](../TopSAP-Next) project with Option A: protocol, authentication, TLS tunnel, session state machine and domain logic are extracted into a cross-platform Rust core; the UI is rebuilt as a mobile-first React + Tailwind app; each native shell only handles system VPN, TUN packet bridging, secure storage and app lifecycle.

> This is an unofficial open-source client and is not affiliated with TopSAP. Use it only with gateways you own and are authorized to access.

## Status

| Module | Status | Notes |
| --- | --- | --- |
| `crates/topsap-core` | Implemented and verified locally | Protocol, auth, TLS tunnel, engine, route policy, profiles and password reset |
| `crates/topsap-platform` | Implemented and verified locally | `TunIo` / `VpnControl` / `SecretStore` and `ChannelTun` test channel |
| `crates/topsap-ffi` | Implemented and verified locally | C ABI + JSON command layer + Android JNI wrapper |
| `ui/` | Implemented and verified locally | Mobile React UI, unified Bridge, mock transport and i18n |
| `android/` | Sources and Gradle project in place | Needs Android SDK/NDK build and real-device verification |
| `ios/` | Sources and XcodeGen project in place | Needs macOS + Xcode + NetworkExtension entitlement |
| `harmony/` | Host scaffold and NAPI bridge in place | Needs DevEco Studio / OHOS SDK VPN extension completion and device verification |

Local verification performed on Windows:

- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets -- -D warnings -A deprecated`
- `cargo test --workspace` (160 tests: core 154, platform 4, FFI 2 — all passed)
- `cd ui && npx tsc --noEmit && npm test && npm run build` (69 frontend tests passed, UI bundle synced to all three shells)

## Features

- Username/password login with image captcha; retries, gateway capability probing and auto-captcha after repeated failures.
- One-time code second factor (`Ret=-40039`) with resend, countdown and up to three retries.
- Forgot password, connected password change, forced password change before login, single-session kick (`-40077`) and password expiry refresh.
- Multiple connection profiles and line modes: single, fastest-of-many, ordered backup; manual line picking.
- Split tunneling using gateway ACL/resource routes; users can exclude subnets in settings.
- System VPN data plane via Android `VpnService`, iOS `PacketTunnelProvider` and HarmonyOS VPN extension.
- Auto reconnect with exponential backoff and jitter, data-plane health checks and DNS probe; session expiry stops futile reconnects.
- Secure credential storage: Android Keystore AES-GCM, iOS Keychain, HarmonyOS Asset Store.
- Mobile UI: bottom navigation (Connect / Session / Logs / Settings), bottom sheets, touch-friendly controls, safe-area support, light/dark theme and Chinese/English UI.

## Architecture

```text
Shared React UI (WebView)
        | Unified Bridge: invoke(id, command, argsJson) / __topsapResolve / __topsapReject / __topsapEvent
        v
Native shell (Android WebView / iOS WKWebView / Harmony ArkWeb)
        | System VPN permission + VpnService / PacketTunnelProvider / VPN extension
        v
topsap-ffi (JSON commands + event queue + ChannelTun packet channel)
        |
        v
topsap-core (login / tunnel / reconnect / health / route policy / profiles)
        | TLS long connection
        v
     TopSAP gateway
```

- Login: `auth_param` -> `gid` (captcha) -> `user_pswd`, compatible with the gateway's unquoted pseudo-JSON.
- Tunnel: a separate TLS connection carrying 16-byte framed packets; `type=15` payload is a raw IPv4 packet.
- Data plane: the native shell reads packets from the system TUN into the core channel; downlink IPv4 packets from the core are written back into the TUN.
- Routing/DNS: the native shell applies `VpnRequired` config via `VpnService.Builder`, `NEPacketTunnelNetworkSettings` or the HarmonyOS VPN extension.

See [docs/PROTOCOL.md](docs/PROTOCOL.md), [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [docs/BRIDGE.md](docs/BRIDGE.md) for details.

## Project Structure

```text
TopSAP-Mobile/
├── Cargo.toml                 # Rust workspace
├── crates/
│   ├── topsap-core/           # Protocol / auth / TLS tunnel / engine / domain
│   ├── topsap-platform/       # Platform traits and ChannelTun
│   └── topsap-ffi/            # C ABI / JSON commands / Android JNI wrapper
├── ui/                        # Shared React 19 + Tailwind 4 mobile UI
│   └── src/
│       ├── bridge/            # Unified native bridge and mock transport
│       ├── pages/             # ConnectPage / SessionPage / LogsPage / SettingsPage
│       ├── components/        # Cards, dialogs and shared controls
│       ├── hooks/             # useEngineEvents / useConnection
│       ├── lib/               # api / i18n / errorText / routePolicy / pure helpers
│       └── types/             # DTO types aligned with the core
├── android/                   # Kotlin WebView + VpnService + JNI project
├── ios/                       # SwiftUI host + PacketTunnelProvider extension
├── harmony/                   # ArkTS/ArkWeb host + NAPI + VPN extension scaffold
├── docs/                      # Architecture, bridge contract, protocol and changelog
├── scripts/                   # UI sync, build and i18n checks
├── README.md / README.en.md
└── AGENTS.md
```

## Quick Start

### Frontend

```bash
cd ui
npm install
npm run dev        # Browser preview with mock bridge
npm run type-check
npm test
npm run build
```

`npm run dev` automatically uses `ui/src/bridge/mock.ts` outside a native shell, so connect/session/settings pages can be previewed without a device.

### Rust Core

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings -A deprecated
cargo test --workspace
```

### Sync UI Bundle

```powershell
powershell -ExecutionPolicy Bypass -File scripts/sync-ui.ps1
```

Copies `ui/dist` into:

- `android/app/src/main/assets/ui/`
- `ios/TopSAPMobile/Resources/ui/`
- `harmony/entry/src/main/resources/rawfile/ui/`

## Platform Builds

### Android

Prerequisites: JDK 17, Android SDK (Platform 35), Android NDK, Rust Android targets and `cargo-ndk`.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-android.ps1
```

The script builds the UI, syncs assets, compiles `libtopsap_mobile.so` into `android/app/src/main/jniLibs/` with `cargo ndk`, then runs Gradle. The first connect triggers the system VPN consent dialog via `VpnService.prepare()`.

Key points:

- `TopSapVpnService` is a foreground service; Android 14+ uses `foregroundServiceType="specialUse"` and notification permission.
- Tunnel TLS sockets are protected via the core's `tls::set_socket_protector` hook calling `VpnService.protect(fd)` to avoid routing loops.
- Passwords are encrypted with Android Keystore AES-GCM and stored in private SharedPreferences.
- Verify on a real device: VPN consent, routes/DNS/MTU, screen-off keepalive, Wi-Fi/cellular handover and OEM background limits.

### iOS

Prerequisites: macOS, Xcode 15+, XcodeGen, Rust iOS target (`aarch64-apple-ios`), Apple Developer Program and NetworkExtension entitlement.

```bash
bash scripts/build-ios.sh
```

Key points:

- The host app hosts the shared UI in `WKWebView` and talks to the extension via `NETunnelProviderSession.sendProviderMessage`.
- `PacketTunnelProvider` runs the shared core in the extension and manages `packetFlow`; it applies `NEPacketTunnelNetworkSettings` and excludes the gateway address.
- Host and extension share App Group `group.dev.topsap.mobile`; passwords live in Keychain.
- Enable NetworkExtension (Packet Tunnel) for both App IDs in the Apple Developer portal and confirm VPN App Review requirements.
- Extension memory/background time is restricted; run long-duration device tests before release.

### HarmonyOS

Prerequisites: DevEco Studio, HarmonyOS NEXT SDK (API 12+), OHOS Rust cross toolchain, Huawei developer account and VPN application qualification.

```bash
bash scripts/build-harmony.sh
```

Key points:

- The host loads the shared UI in ArkWeb; the JS bridge object is `TopSAPBridge`.
- `libtopsap.so` is a NAPI wrapper statically linked with `libtopsap_mobile.a`, exposing `init / call / pollEvent / attachVpn / uplink / downlinkWait`.
- `entry/src/main/ets/vpnextension/TopSapVpnExtension.ets` is currently an entry scaffold: the target SDK's VPN extension APIs for creating the tunnel, configuring routes/DNS and obtaining the TUN channel must be completed in DevEco Studio and wired to the NAPI functions.
- Credential storage uses Asset Store Kit; enum names should be checked against the target SDK.
- HarmonyOS 4 and earlier are Android-compatible and can reuse the Android approach.

## CI and Cleanup Scripts

- `.github/workflows/ci.yml`: pushing a `v*` tag runs core/UI checks, builds the Android APK and unsigned iOS bundle, and creates a GitHub Release; `workflow_dispatch` only builds and uploads artifacts.
- `scripts/clean-deps.ps1` / `scripts/clean-deps.bat`: removes local dependency and generated directories (`target`, `ui/node_modules`, `ui/dist`, Gradle/Hvigor/Xcode build outputs and UI copies synced to native shells). Prompts for confirmation by default; pass `-Yes` to skip.
- `scripts/sync-ui.ps1`: copies `ui/dist` into the Android / iOS / HarmonyOS resource directories.

## Security

- **TLS skips certificate validation and does not send SNI** for gateway compatibility; the TLS layer has no server authentication. Use only on trusted networks; the UI and About page keep the warning.
- **Credentials**: passwords and verification codes are never logged or emitted in events; passwords are stored only in platform secure storage.
- **WebView**: only bundled `ui` assets are loaded; arbitrary file access and external navigation are disabled; only the controlled bridge object is exposed.
- **Routing**: only gateway-pushed IPv4 subnets not excluded by the user are installed; the gateway address is protected on Android via `protect()` and excluded on iOS.
- **Cleanup**: disconnect stops the VPN, releases the TUN and logs out; the core state machine triggers cleanup on failures.

## Known Limitations

1. The data plane is IPv4-only; gateway reachability and service coverage on IPv6-only mobile networks need separate evaluation.
2. iOS extension memory is tight; Tokio + rustls need device soak tests. The extension currently hosts both control and data planes; a host-control + tunnel-only split is a future improvement.
3. HarmonyOS NEXT VPN extension APIs and credentials have not been verified on a device; only the project scaffold and NAPI bridge are provided.
4. Native shells were not compiled or run on this Windows host; use the platform build scripts on the corresponding platform and fix any SDK/signing differences.

## Version History

| Version | Release date | Changelog |
| --- | --- | --- |
| v1.0.0 | 2026-12-23 | [verchanglog/v1.0.0.md](verchanglog/v1.0.0.md) |

## Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — layers and module responsibilities
- [docs/BRIDGE.md](docs/BRIDGE.md) — JS Bridge, FFI and native shell command/event contract
- [docs/PROTOCOL.md](docs/PROTOCOL.md) — login API, tunnel framing and network model
- [docs/CHANGELOG.md](docs/CHANGELOG.md) — change log
- [README.md](README.md) — Chinese documentation

## License

[MIT](LICENSE)

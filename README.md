# TopSAP Mobile

<p><b>天融信 NGVONE / TopSAP SSL VPN 移动端客户端</b> — 共享 Rust 核心 + 共享 React 界面 + Android / iOS / HarmonyOS 原生壳</p>

项目从 [TopSAP-Next](../TopSAP-Next) 桌面版重构而来，采用方案 A：协议、认证、TLS 隧道、会话状态机与领域逻辑抽取为跨平台 Rust 核心；界面重构为移动优先的 React + Tailwind 共享 UI；各平台壳只负责系统 VPN、TUN 数据包桥接、安全存储与前后台生命周期。

> 本客户端为非官方开源客户端，与天融信官方产品无关。仅用于连接你自有的、已授权的网关。

## 当前状态

| 模块 | 状态 | 说明 |
| --- | --- | --- |
| `crates/topsap-core` | 已实现并通过本机验证 | 协议、认证、TLS 隧道、引擎、路由策略、配置与密码重置 |
| `crates/topsap-platform` | 已实现并通过本机验证 | `TunIo` / `VpnControl` / `SecretStore` 与 `ChannelTun` 测试通道 |
| `crates/topsap-ffi` | 已实现并通过本机验证 | C ABI + JSON 命令层 + Android JNI 包装 |
| `ui/` | 已实现并通过本机验证 | 移动端 React UI、统一 Bridge、模拟通道、i18n |
| `android/` | 源码与工程配置已落地 | 待 Android SDK/NDK 环境编译与真机验证 |
| `ios/` | 源码与工程配置已落地 | 需 macOS + Xcode + NetworkExtension entitlement 后编译验证 |
| `harmony/` | 核心桥接与宿主骨架已落地 | 需 DevEco Studio / OHOS SDK 补齐 VPN 扩展 API 与真机验证 |

本次实施环境为 Windows，已执行以下验证：

- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets -- -D warnings -A deprecated`
- `cargo test --workspace`（共 160 项：核心 154、平台 4、FFI 2，全部通过）
- `cd ui && npx tsc --noEmit && npm test && npm run build`（69 项前端测试通过，产物同步到三端资源目录）

## 功能

- **账号密码 + 图形验证码登录**：按网关能力探测结果自动要求或按失败次数触发验证码，验证码 Cookie 与登录会话复用。
- **动态验证码二次认证**：`Ret=-40039` 时弹出短信 / 企业微信动态验证码，支持重发、倒计时与最多 3 次重试。
- **密码流程**：忘记密码两步流程、已连接状态改密、登录前强制改密（到期 / 过弱 / 首登 / 管理员要求）、单点踢出 `-40077` 与密码有效期补偿。
- **多线路**：单线路、多线路优选（并发探测取最快）、多线路备份（顺序重试），支持连接配置管理与手动选路。
- **分流隧道**：网关下发 ACL 目标与门户资源网段作为系统 VPN 路由；支持在设置中排除指定网段。
- **系统 VPN 数据面**：Android `VpnService` / iOS `PacketTunnelProvider` / HarmonyOS VPN 扩展；TUN 与核心之间通过原始 IPv4 包通道交换数据。
- **断线自动重连与数据面自愈**：指数退避 + 抖动；按上下行与 DNS 探活判断单向静默；会话失效时停止无效重连并提示重新登录。
- **安全存储**：Android Keystore AES-GCM、iOS Keychain、HarmonyOS Asset Store；密码、验证码、`session_id` 不写日志与事件。
- **移动端界面**：底部导航（连接 / 会话 / 日志 / 设置）、底部弹窗、触控友好尺寸、安全区适配、深浅色主题与中英文界面。

## 工作原理

```text
共享 React UI（WebView）
        │ 统一 Bridge：invoke(id, command, argsJson) / __topsapResolve / __topsapReject / __topsapEvent
        ▼
平台原生壳（Android WebView / iOS WKWebView / Harmony ArkWeb）
        │ 系统 VPN 授权、VpnService / PacketTunnelProvider / VPN 扩展
        ▼
topsap-ffi（JSON 命令分发 + 事件队列 + ChannelTun 包通道）
        │
        ▼
topsap-core（登录 / 隧道 / 重连 / 健康检查 / 路由策略 / 配置）
        │ TLS 长连接
        ▼
     TopSAP 网关
```

- 登录与注册：`auth_param` → `gid`（图形验证码）→ `user_pswd`，兼容网关无引号伪 JSON。
- 隧道：独立 TLS 长连接 + 16 字节固定头自定义帧，`type=15` 载荷为完整 IPv4 报文。
- 数据面：原生壳从系统 TUN 读包写入核心通道，核心拆帧后把下行 IPv4 包写回原生壳注入 TUN。
- 路由与 DNS：由原生壳按核心下发的 `VpnRequired` 配置写入系统 VPN（Android `VpnService.Builder` / iOS `NEPacketTunnelNetworkSettings` / HarmonyOS VPN 扩展）。

完整协议见 [docs/PROTOCOL.md](docs/PROTOCOL.md)，模块架构见 [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)，桥接契约见 [docs/BRIDGE.md](docs/BRIDGE.md)。

## 项目结构

```text
TopSAP-Mobile/
├── Cargo.toml                 # Rust workspace
├── crates/
│   ├── topsap-core/           # 协议 / 认证 / TLS 隧道 / 引擎 / 领域逻辑
│   ├── topsap-platform/       # 平台抽象 trait 与 ChannelTun
│   └── topsap-ffi/            # C ABI / JSON 命令 / Android JNI 包装
├── ui/                        # 移动端 React 19 + Tailwind 4 共享界面
│   └── src/
│       ├── bridge/            # 统一原生桥接与模拟实现
│       ├── pages/             # ConnectPage / SessionPage / LogsPage / SettingsPage
│       ├── components/        # 卡片、弹窗与通用控件
│       ├── hooks/             # useEngineEvents / useConnection
│       ├── lib/               # api / i18n / errorText / routePolicy / 纯函数
│       └── types/             # 与核心 DTO 对齐
├── android/                   # Kotlin WebView + VpnService + JNI 工程
├── ios/                       # SwiftUI 宿主 + PacketTunnelProvider 扩展
├── harmony/                   # ArkTS/ArkWeb 宿主 + NAPI + VPN 扩展骨架
├── docs/                      # 架构、桥接契约、协议与变更记录
├── scripts/                   # 前端同步、构建与文案检查脚本
├── README.md / README.en.md
└── AGENTS.md
```

## 快速开始

### 1. 前端

```bash
cd ui
npm install
npm run dev        # 浏览器预览（自动启用模拟桥接）
npm run type-check
npm test
npm run build
```

`npm run dev` 默认在非原生环境使用 `ui/src/bridge/mock.ts`，无需设备即可预览连接、会话与设置页面。

### 2. Rust 核心

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings -A deprecated
cargo test --workspace
```

### 3. 同步界面产物

```powershell
powershell -ExecutionPolicy Bypass -File scripts/sync-ui.ps1
```

脚本将 `ui/dist` 复制到：

- `android/app/src/main/assets/ui/`
- `ios/TopSAPMobile/Resources/ui/`
- `harmony/entry/src/main/resources/rawfile/ui/`

## 平台构建

### Android

前置条件：JDK 17、Android SDK（Platform 35）、Android NDK、Rust Android 目标（`aarch64-linux-android` 等）、`cargo-ndk`。

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-android.ps1
```

脚本会构建 UI、同步资源、用 `cargo ndk` 编译 `libtopsap_mobile.so` 到 `android/app/src/main/jniLibs/`，再执行 Gradle 构建。首次连接由 `VpnService.prepare()` 拉起系统 VPN 授权弹窗。

关键点：

- `TopSapVpnService` 是前台服务，Android 14+ 已声明 `foregroundServiceType="specialUse"` 与通知权限。
- 隧道 TLS 套接字通过核心的 `tls::set_socket_protector` 钩子调用 `VpnService.protect(fd)` 防止流量自环。
- 密码使用 Android Keystore AES-GCM 加密后存入私有 SharedPreferences。
- 需真机验证：VPN 授权、路由/DNS/MTU、锁屏保活、WiFi/蜂窝切换、厂商后台限制。

### iOS

前置条件：macOS、Xcode 15+、XcodeGen、Rust iOS 目标（`aarch64-apple-ios`）、Apple Developer Program 与 NetworkExtension entitlement。

```bash
bash scripts/build-ios.sh
```

关键点：

- 宿主 App 使用 `WKWebView` 承载共享 UI，通过 `NETunnelProviderSession.sendProviderMessage` 与扩展进程通信；扩展进程运行共享核心并管理 `packetFlow`。
- `PacketTunnelProvider` 按核心下发参数设置 `NEPacketTunnelNetworkSettings`（地址、路由、DNS、MTU），并排除网关地址防止环路。
- 宿主与扩展共享 App Group `group.dev.topsap.mobile`；密码存 Keychain。
- 需要在 Apple Developer 后台为 App ID 与扩展 App ID 开启 NetworkExtension（Packet Tunnel）能力，并确认 VPN 类应用审核要求。
- 扩展内存与后台时间严格受限，上线前必须在真机做长时间连接与内存验证。

### HarmonyOS

前置条件：DevEco Studio、HarmonyOS NEXT SDK（API 12+）、OHOS Rust 交叉编译工具链、华为开发者账号与 VPN 类应用权限/资质确认。

```bash
bash scripts/build-harmony.sh
```

关键点：

- 宿主使用 ArkWeb 加载共享 UI，JS 桥对象名为 `TopSAPBridge`。
- `libtopsap.so` 是 NAPI 包装层，静态链接 `libtopsap_mobile.a`，向 ArkTS 暴露 `init / call / pollEvent / attachVpn / uplink / downlinkWait`。
- `entry/src/main/ets/vpnextension/TopSapVpnExtension.ets` 目前是入口骨架：目标 SDK 中 VPN 扩展创建连接、配置路由/DNS 与获取 TUN 通道的具体 API 需在 DevEco Studio 中按实际 API 版本补齐，并将 TUN 包接入 `attachVpn` / `uplink` / `downlinkWait`。
- 凭据存储使用 Asset Store Kit，目标 SDK 枚举名需在 DevEco 中确认。
- HarmonyOS 4 及更早兼容 Android，可直接评估 Android 方案。

## CI 与清理脚本

- `.github/workflows/ci.yml`：推送 `v*` 标签触发核心与界面检查、Android APK 与 iOS 未签名包构建，并自动创建 GitHub Release；`workflow_dispatch` 仅构建上传产物。
- `scripts/clean-deps.ps1` / `scripts/clean-deps.bat`：清理本地依赖与生成目录（`target`、`ui/node_modules`、`ui/dist`、Gradle/Hvigor/Xcode 构建目录与原生壳同步的 UI 副本等），默认交互确认，传 `-Yes` 可跳过确认。
- `scripts/sync-ui.ps1`：将 `ui/dist` 同步到 Android / iOS / HarmonyOS 资源目录。

## 安全说明

- **TLS 不校验证书链、不发送 SNI**：这是与官方客户端一致的协议约束，TLS 层没有身份认证能力，仅应在可信网络中使用；界面与关于页已保留提示。
- **密码与验证码**：不写日志、不进事件 payload；密码仅保存在平台安全存储。
- **WebView**：仅加载内置 `ui` 资源，禁用任意文件访问与外部导航，只暴露受控桥接对象。
- **路由**：仅注入网关下发且未被用户排除的 IPv4 网段；网关地址在 Android 通过 `protect()`、iOS 通过排除路由避免进入自身 VPN。
- **清理**：断开时停止 VPN、释放 TUN、注销会话；异常失败时由核心状态机触发清理。

## 已知边界

1. 协议数据面仅处理 IPv4；IPv6-only 移动网络下的网关可达性与业务覆盖需单独评估。
2. iOS 扩展进程内存受限，Tokio + rustls 长时间运行需要真机压测；当前扩展同时承担控制面与数据面，后续可拆分为宿主控制面 + 扩展纯数据面。
3. HarmonyOS NEXT 的 VPN 扩展 API 与权限资质尚未真机验证，当前仅提供工程骨架与 NAPI 桥接。
4. 原生壳源码未在本次 Windows 环境中编译和真机运行，平台构建脚本需在对应平台执行并修正 SDK/签名差异。

## 版本历史

| 版本 | 发布日期 | 更新日志 |
| --- | --- | --- |
| v1.0.0 | 2026-12-23 | [verchanglog/v1.0.0.md](verchanglog/v1.0.0.md) |

## 文档

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — 分层架构与模块职责
- [docs/BRIDGE.md](docs/BRIDGE.md) — JS Bridge、FFI 与原生壳命令/事件契约
- [docs/PROTOCOL.md](docs/PROTOCOL.md) — 登录接口、隧道帧格式与网络模型
- [docs/CHANGELOG.md](docs/CHANGELOG.md) — 变更记录
- [README.en.md](README.en.md) — English documentation

## License

[MIT](LICENSE)

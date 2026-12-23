# TopSAP Mobile 架构设计

## 1. 目标

在 TopSAP-Next 已验证协议的基础上，构建 Android、iOS、HarmonyOS 三端移动客户端：

- 登录、协议、TLS 隧道、会话状态机与领域逻辑跨平台共享
- 界面一套代码，移动端优先，通过统一 Bridge 适配不同 WebView
- 原生壳只处理系统 VPN、TUN 包桥接、安全存储、前后台与权限
- 每个平台可以独立构建、测试与发布

## 2. 分层

```text
┌─────────────────────────────────────────────────────────────┐
│ ui/ 共享 React 19 + Tailwind 4 移动界面                       │
│  pages: 连接 / 会话 / 日志 / 设置                              │
│  lib/api.ts（唯一能力边界）→ bridge/index.ts（统一桥接）        │
└───────────────────────┬─────────────────────────────────────┘
                        │ invoke(id, command, argsJson)
                        │ __topsapResolve / __topsapReject / __topsapEvent
┌───────────────────────▼─────────────────────────────────────┐
│ 平台原生壳                                                    │
│ Android: MainActivity + TopSapVpnService + WebBridge          │
│ iOS: SwiftUI 宿主 + ProviderClient + PacketTunnelProvider     │
│ Harmony: EntryAbility + ArkWeb + TopSapBridge + VPN 扩展       │
└───────────────────────┬─────────────────────────────────────┘
                        │ FFI / JSON
┌───────────────────────▼─────────────────────────────────────┐
│ crates/topsap-ffi                                            │
│  commands.rs（JSON 命令分发） / EventQueue / NativeVpnControl │
│  lib.rs（C ABI） / android.rs（JNI 包装）                      │
└───────────────────────┬─────────────────────────────────────┘
                        │
┌───────────────────────▼─────────────────────────────────────┐
│ crates/topsap-core                                           │
│  auth / protocol / tunnel / tls / engine / domain / 领域模块   │
└───────────────────────┬─────────────────────────────────────┘
                        │ trait
┌───────────────────────▼─────────────────────────────────────┐
│ crates/topsap-platform                                       │
│  TunIo / VpnControl / SecretStore / VpnConfig / ChannelTun    │
└─────────────────────────────────────────────────────────────┘
```

## 3. Rust Crate 职责

### 3.1 `topsap-core`

| 模块 | 职责 |
| --- | --- |
| `auth` | 极简 HTTPS 客户端、伪 JSON 解析、登录、验证码、短信二次认证、改密、忘记密码、单点踢出 |
| `protocol` | 16 字节帧编解码、流式拆帧、IPv4 识别与 UDP 端口提取 |
| `tunnel` | TLS 长连接、CONNECT 前言、登录帧/确认帧/通知帧/数据帧、握手回应解析与错误分类 |
| `tls` | rustls + ring 唯一配置；跳过证书链校验、不发 SNI；`set_socket_protector` 钩子 |
| `engine` | `connect` / `disconnect` / 改密 / 验证码交互 / 自动重连 / 数据面健康恢复 / 事件发射 |
| `domain::dto` | 前端与原生壳共享 DTO、`AppSettings`、`EngineEvent` |
| `profiles` | 连接配置校验、增删改查、导入导出（文件路径参数，无桌面依赖） |
| `settings` | 设置读写与清洗 |
| `route_policy` | 路由归一化、过滤、缓存与快照 |
| `password_reset` | 忘记密码重置标记与登录期有效期补偿 |
| `operations` | 验证码、忘记密码、登录前改密等无会话操作 |

引擎通过 `topsap_platform::VpnControl` 启动系统 VPN 并取得 `TunIo`；不再直接接触 Wintun、路由命令或 Tauri。

### 3.2 `topsap-platform`

- `VpnConfig` / `VpnRoute`：核心下发给原生系统的 VPN 参数（VIP、掩码、DNS、MTU、IPv4 路由）
- `TunIo`：`wait_readable` / `recv_packet` / `send_packet`，与平台 TUN 或内存通道对接
- `VpnControl`：异步 `start(config) -> Arc<dyn TunIo>` 与 `stop()`
- `SecretStore`：密码安全存储抽象；测试用 `MemorySecretStore`
- `ChannelTun`：双向内存 IP 包队列；生产通过 FFI 的 `attach_vpn` / `uplink` / `downlink_wait` 使用

### 3.3 `topsap-ffi`

- `CoreHandle`：Tokio 运行时、`Engine`、`EventQueue`、`NativeVpnControl`、`MemorySecretStore`
- `NativeVpnControl::start`：推送 `vpn_required` 事件并等待原生壳 `attach_vpn`（或 `attach_vpn_failed`）
- `ChannelTun` 模式：原生壳从系统 TUN 读包调用 `topsap_vpn_uplink`，下行循环调用 `topsap_vpn_downlink_wait`
- C ABI 命令：`topsap_create` / `topsap_destroy` / `topsap_call` / `topsap_poll_event` / `topsap_attach_vpn` / `topsap_attach_vpn_failed` / `topsap_vpn_uplink` / `topsap_vpn_downlink_wait` / `topsap_free_string`
- Android JNI 包装：`Java_dev_topsap_mobile_NativeBridge_*`，创建核心时注册 `VpnService.protect` 保护钩子

## 4. 连接状态机

阶段：`idle → probing → (captcha_pending) → authenticating → (sms_pending) → creating_tun → handshaking → configuring → connected`

异常路径：`connected → reconnecting → connected`（重连成功）或 `failed`（超限 / 会话失效 / 网关拒绝）。用户断开进入 `disconnecting → idle`。

关键行为：

- 自动重连退避 2/4/8/16/32/60 秒，带 ±20% 抖动；次数由设置控制，0 为不限
- 数据面健康窗口 15 秒、宽限 30 秒；上行卡死、下行静默、投递失败与 DNS 探活连续失败触发恢复
- 会话失效类网关错误直接断开并提示重新登录，不做隧道级重放
- `VpnRequired` 事件携带完整 `VpnConfig`；原生壳配置系统 VPN 后连接通道，失败时回传 `attach_vpn_failed`

## 5. 平台适配

### 5.1 Android

- `MainActivity`：`WebView` 加载 `file:///android_asset/ui/index.html`，注入 `TopSAPBridge` JS 对象
- `WebBridge`：后台线程分发命令，处理凭据与 `open_url` 等本地命令，其余调用 `NativeBridge.nativeCall`
- `TopSapVpnService`：`VpnService.Builder` 配置地址、DNS、路由、MTU；前台通知；上行读取 TUN 写入核心通道，下行从核心通道写回 TUN
- `VpnService.prepare()` 授权在 `MainActivity.onActivityResult` 完成；拒绝时调用 `nativeAttachVpnFailed`
- `TopSapVpnService.protectSocket(fd)` 通过 Rust 的 TLS 套接字保护钩子调用 `VpnService.protect(fd)`
- 凭据：`CredentialStore` 使用 Android Keystore AES-GCM
- 网络断开或系统撤销 VPN 时，服务关闭线程与 fd，并尝试调用核心 `disconnect`

### 5.2 iOS

- 宿主 App：SwiftUI + WKWebView，`NativeBridge` 处理 JS 消息；Keychain 存密码；`ProviderClient` 管理与扩展的连接
- 宿主与扩展通过 `NETunnelProviderSession.sendProviderMessage` 通信：
  - `invoke`：宿主发送命令，扩展立即确认并在后台调用核心，结果作为 `bridge_response` 事件返回
  - `poll`：宿主循环拉取扩展示事件队列
- `PacketTunnelProvider`：扩展进程创建核心、轮询核心事件；收到 `vpn_required` 后配置 `NEPacketTunnelNetworkSettings`，排除网关地址，然后 `topsap_attach_vpn`
- packetFlow：`readPackets` 上行调用 `topsap_vpn_uplink`；下行线程 `topsap_vpn_downlink_wait` 后调用 `writePackets`
- 需要 NetworkExtension entitlement 与 App Group `group.dev.topsap.mobile`

### 5.3 HarmonyOS

- 宿主：`UIAbility` + `Web` 组件加载 `$rawfile('ui/index.html')`，`TopSAPBridge` 通过 `javaScriptProxy` 暴露 `invoke`
- NAPI：`entry/src/main/cpp/napi_init.cpp` 链接 Rust 静态库 `libtopsap_mobile.a`，导出 `init / close / call / pollEvent / attachVpn / attachVpnFailed / uplink / downlinkWait`
- 命令在 `taskpool` 中执行，避免阻塞 UI；事件用定时轮询 `pollEvent(0)` 转发到 WebView
- 凭据：Asset Store Kit
- VPN 扩展：`TopSapVpnExtension.ets` 目前为入口骨架；需在 DevEco Studio 按目标 SDK 补齐 VPN 扩展连接、路由/DNS/MTU 与 TUN 通道，并接入 NAPI 的 attach/uplink/downlinkWait

## 6. 前端结构

- `src/bridge/index.ts`：统一桥接协议，自动识别 Android `window.TopSAPBridge` 与 iOS `window.webkit.messageHandlers.topsap`，开发环境或显式 mock 时使用 `mock.ts`
- `src/lib/api.ts`：全部命令封装，组件只能通过 `api` 访问能力
- `src/hooks/useEngineEvents.ts`：状态、日志、统计、验证码、短信挑战、改密与到期提醒视图状态
- `src/pages/ConnectPage.tsx`：连接状态、登录表单、连接配置与线路选择、改密与忘记密码入口
- `src/pages/SessionPage.tsx`：资源列表、流量图、基本信息与登录信息
- `src/pages/LogsPage.tsx`：运行日志与 TLS 风险提示
- `src/pages/SettingsPage.tsx`：连接管理、通用设置、路由范围、外观与关于
- `src/lib/i18n.tsx` + `errorText.ts`：中英文界面与后端错误英文映射

## 7. 安全与清理

| 项 | 实现 |
| --- | --- |
| 密码 | 平台安全存储；忘记 / 修改 / 重置成功后清理旧密码 |
| 日志 | 密码、验证码、`session_id` 不入日志与事件 |
| TLS | 不校验证书链、不发 SNI；界面持续提示 |
| WebView | 仅内置资源；禁止外部导航；Android 禁止内容访问 |
| 路由 | 仅网关下发且未被排除的 IPv4 网段；网关地址旁路或排除 |
| 生命周期 | 核心取消令牌、任务 abort/await、TUN 关闭、注销会话、VPN 停止 |

## 8. 验证

本机验证命令见 `AGENTS.md` 与 `README.md`。平台真机验证清单：

| 平台 | 验证项 |
| --- | --- |
| Android | Gradle 构建、VPN 授权、`protect()`、前后台切换、网络切换、锁屏保活、真实网关连接与内网访问 |
| iOS | XcodeGen / Xcode 构建、entitlement、App Group、Provider Message、扩展内存、packetFlow、真实网关 |
| HarmonyOS | Rust OHOS 交叉编译、NAPI 加载、ArkWeb 桥接、VPN 扩展 API 与权限、真机连接 |

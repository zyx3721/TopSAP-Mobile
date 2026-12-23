# TopSAP-Mobile 项目开发规范

本文档为 AI 助手与协作者提供 TopSAP Mobile 的开发指导。项目为 TopSAP-Next 的移动端重构版本，目标平台为 Android、iOS、HarmonyOS。

## 1. 范围与原则

- 项目形态：共享 Rust 核心（`crates/`）+ 共享移动端 React UI（`ui/`）+ 三端原生壳（`android/`、`ios/`、`harmony/`）
- 不再引入 Tauri、Wintun、Windows/macOS/Linux 桌面系统调用、托盘、自动更新、系统代理绕过或桌面 DNS 预检
- 桌面端 TopSAP-Next 保持独立仓库，不回写移动端专属改动
- 协议行为以 `docs/PROTOCOL.md` 为准；登录、隧道、重连与错误映射优先复用 `topsap-core`
- 数据面只处理 IPv4；IPv6 场景需先评估再实现

## 2. 分层职责

- `crates/topsap-core`
  - `auth/`：登录三步骤、验证码策略、短信二次认证、忘记密码、改密、单点踢出
  - `protocol/`：16 字节帧编解码与流式拆帧
  - `tunnel/`：TLS 长连接、握手状态机、双向数据泵
  - `tls.rs`：全项目唯一 TLS 配置入口；不校验证书链、不发 SNI；提供 `set_socket_protector` 供 Android 注入 `VpnService.protect`
  - `engine/`：连接编排、事件输出、自动重连、数据面健康检查与 DNS 探活
  - `domain/`、`profiles.rs`、`settings.rs`、`route_policy.rs`、`password_reset.rs`、`operations.rs`：无 Tauri/系统依赖的领域逻辑
- `crates/topsap-platform`
  - 只定义 `TunIo`、`VpnControl`、`SecretStore`、`VpnConfig` 与 `ChannelTun`
  - 不引入平台系统库；测试使用 `ChannelTun` 与 `MemorySecretStore`
- `crates/topsap-ffi`
  - JSON 命令分发（`src/commands.rs`）、事件队列、`NativeVpnControl`、C ABI（`src/lib.rs`）
  - Android JNI 包装（`src/android.rs`）仅在 `target_os = "android"` 编译
- `ui/`
  - `src/bridge/`：唯一原生桥接实现与模拟通道；`src/lib/api.ts` 是唯一组件侧能力边界，组件禁止直接调用 `invoke` 或原生对象
  - `src/pages/`：移动端页面装配；`src/components/`：展示与弹窗组件；`src/hooks/`：事件与连接状态
  - `src/lib/i18n.tsx`：中英文词条；`src/lib/errorText.ts`：后端中文错误英文映射
- `android/`
  - `MainActivity`：WebView 宿主与 VPN 授权回调
  - `TopSapVpnService`：前台 VPN 服务、`VpnService.Builder` 配置、TUN 数据包泵与 `protectSocket`
  - `WebBridge`：`TopSAPBridge` JS 接口、凭据拦截、事件轮询与结果回传
  - `CredentialStore`：Android Keystore AES-GCM
- `ios/`
  - 宿主 App：WKWebView、`NativeBridge`、`ProviderClient`、Keychain
  - `PacketTunnelProvider`：扩展进程运行共享核心与 `packetFlow`
  - `Shared/`：C 头文件与跨 target Swift 文件
- `harmony/`
  - `TopSapBridge`、`CoreWorker`、`CredentialStore`、`EntryAbility`、`Index` 与 NAPI C++ 包装
  - VPN 扩展入口 `TopSapVpnExtension.ets` 需按目标 SDK 补齐

## 3. 修改后验证口径

本机（Windows 可执行部分）：

```bash
# Rust
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings -A deprecated
cargo test --workspace

# 前端
cd ui
npx tsc --noEmit
npm test
npm run build
```

- 修改 `ui/` 文案后：更新 `i18n.tsx` 中英文词条；修改后端错误文案时同步 `errorText.ts` 与 `errorText.test.ts`
- 修改 `docs/ARCHITECTURE.md` / `ui/package.json` 等结构时同步 `README.md` 与 `README.en.md`
- 检查缺失词条：`python scripts/check_i18n.py`
- 原生工程改动无法在本机验证时，必须在交付说明中明确列出未验证项与对应平台真机验证步骤

## 4. 桥接契约纪律

新增或修改命令/事件时，以下位置必须同步，不能只改一端：

1. `crates/topsap-core` DTO / 引擎事件
2. `crates/topsap-ffi/src/commands.rs`
3. `ui/src/types/engine.ts`、`ui/src/lib/api.ts`、`ui/src/bridge/mock.ts`
4. Android `WebBridge.kt`、iOS `NativeBridge.swift`、Harmony `TopSapBridge.ets`（若涉及平台命令或凭据拦截）
5. `docs/BRIDGE.md`

凭据相关命令（`load_password` / `has_saved_password` / `delete_password`）由原生壳本地安全存储处理，不转发核心；`connect` / 改密 / 重置密码成功后由原生壳更新本地密码存储。

## 5. 代码与注释纪律

- 所有文件 UTF-8（无 BOM），禁止中文乱码
- 注释只允许：顶层声明上方一句话说明、文件顶部模块职责、必要的外部协议说明、必要的安全与系统约束说明
- 禁止函数体内解释性注释、配置字面量内注释、行尾注释与 JSX 注释分节（`{/* 分节名 */}` 一词除外）
- Rust 锁只在同步块内短持有，任何 `async` 函数不得跨 `.await` 持有 `std::sync::Mutex`
- 长驻异步任务持有 `CancellationToken`，退出前 abort/await 或 join，不留无主任务
- 前端保持 2 空格缩进、双引号、分号；图标从 `lucide-react` 引入；颜色使用主题变量类，禁止新增硬编码 hex
- 单文件超过 600 行需评估按职责拆分；不拆分时在交付说明中说明原因

## 6. 安全纪律

- 严禁硬编码密钥、token、网关地址、测试账号与密码
- 密码、验证码、`session_id`、SPA key 禁止写入日志、事件 payload 与通知
- 不得为“顺手加上”的证书校验改动破坏网关兼容性；网关协议要求跳过证书链校验且不发 SNI
- WebView 仅加载内置资源，禁止放开任意文件访问与外部导航
- Android 隧道套接字必须经过 `VpnService.protect()`；iOS 必须排除网关地址路由
- 不执行破坏性命令，不擅自提交或推送

## 7. Git 与交付

- 每次提交围绕一个逻辑变更，使用简体中文 Conventional Commits：`<type>: <简要中文说明>`
- 禁止 `git add .`，逐文件添加
- 提交前必须获得用户明确许可；除非明确要求，不推送到远程
- 交付说明包含：改动摘要、已执行验证与结果、未验证的平台项与真机步骤、文档同步情况

## 8. 文档同步

- 结构、模块、桥接协议、平台能力变化时同步：`README.md`、`README.en.md`、`docs/ARCHITECTURE.md`、`docs/BRIDGE.md`
- 协议行为变化时同步 `docs/PROTOCOL.md` 并标注实测或推断
- 版本变更记录维护在 `docs/CHANGELOG.md`

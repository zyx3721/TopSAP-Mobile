# 变更记录

## v1.0.0

发布日期：2026-12-23

### 首版发布

- 完成移动端项目重构：共享 Rust 核心、共享 React 移动界面、Android / iOS / HarmonyOS 原生壳源码与工程配置
- 新增 GitHub Actions CI/CD：核心与界面检查、Android APK 与 iOS 未签名包构建、标签自动创建 Release
- 新增依赖清理脚本与平台构建/同步/验证脚本
- 完成本地与 CI 编译验证；真机与 HarmonyOS VPN 扩展待后续验证，详见 `verchanglog/v1.0.0.md`

## v0.1.0

### 重构与迁移

- 从 TopSAP-Next 复制并重组为移动端项目：删除 Tauri、Wintun、桌面网络配置、托盘、自动更新、代理绕过、DNS 预检、安装器与桌面文档
- 抽取 `topsap-core`：迁移协议、认证、TLS、隧道、健康检查、探活、状态机与领域逻辑；新增移动端 `Engine`，通过 `VpnControl` / `TunIo` 与平台解耦
- 新增 `topsap-platform`：`VpnConfig`、`TunIo`、`VpnControl`、`SecretStore`、`ChannelTun` 与内存测试替身
- 新增 `topsap-ffi`：C ABI、JSON 命令分发、事件队列、`NativeVpnControl` 与 Android JNI 包装；TLS 增加套接字保护钩子供 `VpnService.protect` 使用

### 前端

- 重写为移动端优先界面：底部导航（连接 / 会话 / 日志 / 设置）、底部弹窗、安全区与触控尺寸适配
- 新增统一 Bridge（`ui/src/bridge/`）：Android/iOS/Harmony 共用请求/回调/事件协议，开发环境自动使用模拟通道
- 删除桌面专属页面与组件（侧栏、诊断自检、DNS 告警、代理绕过、更新弹窗、桌面设置弹窗）
- 新增连接管理、通用设置、路由范围、外观与关于移动页面；补充 Keychain/Keystore/HUKS 与 TLS 风险提示文案
- 同步中英文词条与后端错误英文映射

### 原生壳

- Android：WebView 宿主、`TopSAPVpnService`（前台服务、`VpnService.Builder`、TUN 包泵、`protectSocket`）、JNI 桥、Keystore 凭据存储与 Gradle 工程
- iOS：SwiftUI 宿主 + WKWebView、Keychain、`ProviderClient` Provider Message 轮询、`PacketTunnelProvider` 与 XcodeGen 工程
- HarmonyOS：ArkWeb 宿主、`TopSAPBridge`、`taskpool` 命令执行、NAPI C++ 包装、Asset Store 凭据封装与 VPN 扩展入口骨架

### 验证

- `cargo fmt --all --check`、`cargo clippy --workspace --all-targets -- -D warnings -A deprecated`、`cargo test --workspace` 通过
- `cd ui && npx tsc --noEmit && npm test && npm run build` 通过，69 项前端测试通过
- Android/iOS/HarmonyOS 原生工程未在 Windows 本机编译，详见 README 平台构建与真机验证清单

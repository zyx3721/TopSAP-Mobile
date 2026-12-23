# 桥接契约

本文档定义共享前端、原生壳、FFI 与核心之间的命令和事件协议。任何新增或修改都必须保持四处同步：核心 DTO/引擎、`topsap-ffi` 分发、前端 `types/api/mock`、原生壳桥接实现。

## 1. JS 与原生壳协议

### 1.1 原生壳暴露给 WebView 的对象

- 对象名：`TopSAPBridge`
- 方法：`invoke(id: string, command: string, argsJson: string): void`
- Android：`WebView.addJavascriptInterface(webBridge, "TopSAPBridge")`
- HarmonyOS：ArkWeb `javaScriptProxy({ object, name: "TopSAPBridge", methodList: ["invoke"], controller })`
- iOS：`window.webkit.messageHandlers.topsap.postMessage({ id, command, args })`（前端桥接层自动识别）

### 1.2 回调全局函数

原生壳完成请求后调用：

```js
window.__topsapResolve(id, dataJson);   // dataJson 为结果 JSON 字面量
window.__topsapReject(id, errorText);   // errorText 为 UTF-8 字符串
```

事件推送：

```js
window.__topsapEvent(eventJson);        // eventJson 为 EngineEvent JSON
```

`id` 由前端生成并保证唯一；`argsJson` 是 JSON 对象字符串。原生壳必须把结果与事件回放到主线程/UI 线程执行 `evaluateJavascript` / `runJavaScript`。

### 1.3 结果信封

FFI 的 `topsap_call` 返回：

```json
{ "ok": true, "data": <json> }
```

或：

```json
{ "ok": false, "error": "中文错误" }
```

原生壳解析信封后，把 `data` 作为 `__topsapResolve` 的 JSON 字面量传入，把 `error` 传给 `__topsapReject`。

## 2. 命令

| 命令 | 参数 | 结果 | 说明 |
| --- | --- | --- | --- |
| `app_info` | `{}` | `AppInfo` | 版本、平台、架构 |
| `connect` | `{ form: LoginForm }` | `SessionSummary` | 完成登录、系统 VPN、隧道与数据面；成功后可保存/删除密码 |
| `disconnect` | `{}` | `null` | 主动断开并释放系统 VPN |
| `engine_snapshot` | `{}` | `Stats` | 当前流量与包计数快照 |
| `session_summary` | `{}` | `SessionSummary \| null` | 当前会话与资源 |
| `submit_captcha` | `{ code }` | `boolean` | 提交图形验证码 |
| `submit_sms` | `{ code }` | `boolean` | 提交动态验证码 |
| `submit_route_conflict` | `{ accept }` | `boolean` | 预留的路由冲突确认 |
| `resend_sms` | `{}` | `number` | 重发动态验证码，返回有效期秒数 |
| `change_password` | `{ oldPassword, newPassword }` | `null` | 已连接状态改密，成功后核心注销会话 |
| `change_password_for_login` | `{ gateway, port, user, oldPassword, newPassword }` | `null` | 登录前强制改密 |
| `fetch_captcha` | `{ gateway, port }` | `CaptchaDto` | 获取图形验证码 PNG Base64 与 Cookie |
| `probe_lines` | `{ lines, timeout }` | `LineProbe[]` | 并发探测线路延迟 |
| `forget_password` | `{ gateway, port, user, code, cookie }` | `ForgetPasswordResult` | 忘记密码第一步 |
| `reset_password` | `{ gateway, port, user, sms, newPassword, cookie }` | `ForgetPasswordResult` | 忘记密码第二步；成功后核心写入重置标记并清理旧密码 |
| `list_connections` | `{}` | `ProfileStore` | 连接配置列表 |
| `save_connection` | `{ profile }` | `ConnectionProfile` | 新增或覆盖连接配置 |
| `delete_connection` | `{ name }` | `null` | 删除连接配置 |
| `set_active_connection` | `{ name }` | `null` | 设为默认配置 |
| `clear_connections` | `{}` | `null` | 清空连接配置 |
| `load_settings` | `{}` | `AppSettings` | 读取设置 |
| `save_settings` | `{ settings }` | `null` | 保存并清洗设置 |
| `route_policy` | `{}` | `RoutePolicySnapshot` | 当前会话或缓存路由的生效范围 |
| `open_log_dir` | `{}` | `string` | 原生壳返回日志目录或在本地处理 |
| `open_url` | `{ url }` | `null` | 原生壳在本地打开 HTTP/HTTPS 链接 |
| `load_password` | `{ user }` | `string \| null` | 原生壳安全存储本地处理 |
| `has_saved_password` | `{ user }` | `boolean` | 原生壳安全存储本地处理 |
| `delete_password` | `{ user }` | `null` | 原生壳安全存储本地处理 |

凭据命令由原生壳拦截处理，不经过 FFI；`connect` / 改密 / 重置密码成功后由原生壳更新本地安全存储（`remember=true` 且成功时保存，否则删除）。FFI 中的同名命令仅作为无原生桥时的最小回退。

## 3. 事件

`EngineEvent` 使用 `tag = "kind", rename_all = "snake_case"`：

| kind | 字段 | 说明 |
| --- | --- | --- |
| `state` | `state`, `label`, `detail`, `abnormal` | 状态机变化；`state` 取值见 `EnginePhase` |
| `log` | `line` | 运行日志（已脱敏） |
| `stats` | `stats` | 每秒流量统计 |
| `captcha` | `png_base64` | 图形验证码 PNG Base64 |
| `sms_challenge` | `challenge`, `message?` | 动态验证码挑战与重试原因 |
| `password_change_required` | `code`, `user`, `host`, `port`, `message` | 网关要求登录前改密 |
| `expiry_reminder` | `account_end`, `password_remind` | 账号/密码到期提醒 |
| `vpn_required` | `config: VpnConfig` | 请求原生壳建立系统 VPN；`config` 含 `gateway`, `gateway_ip`, `vip`, `vip_mask`, `dns1`, `dns2`, `mtu`, `routes[]` |
| `error` | `message` | 需要界面提示的错误 |

iOS 宿主还会收到原生 `bridge_response` 事件（`{ kind, id, ok, data, error }`），由 `ProviderClient` 消费并转换为 `__topsapResolve` / `__topsapReject`，不转发给共享 UI。

## 4. 系统 VPN 握手流程

1. 前端调用 `connect`。
2. 核心完成网关探测、登录（验证码/短信交互通过事件与 `submit_*` 命令完成）与路由过滤。
3. 核心通过 `VpnControl::start(config)` 推送 `vpn_required`，并等待通道。
4. 原生壳配置系统 VPN：
   - Android：`VpnService.prepare()` → `TopSapVpnService` 使用 `VpnService.Builder` 配置地址/DNS/MTU/路由并 `establish()` → `NativeBridge.nativeAttachVpn(handle)`。
   - iOS：`PacketTunnelProvider` 设置 `NEPacketTunnelNetworkSettings`（排除网关地址）→ `topsap_attach_vpn`。
   - HarmonyOS：VPN 扩展配置系统 VPN 并取得 TUN 通道 → `attachVpn()`。
5. 原生壳 `attach_vpn` 后，核心打开 TLS 隧道并启动数据泵；原生壳启动 TUN 读循环与下行写循环。
6. 失败时原生壳调用 `attach_vpn_failed(error)`，核心清理并返回连接错误。

## 5. TUN 包通道

使用内存包通道（`ChannelTun`）统一三端：

| 方向 | 原生壳操作 | FFI / NAPI |
| --- | --- | --- |
| 上行 | 从 TUN 读取一个 IP 包后写入核心 | `topsap_vpn_uplink(handle, data, len)` / `topsap.uplink(arrayBuffer)` |
| 下行 | 等待并取出核心下行包后写入 TUN | `topsap_vpn_downlink_wait(handle, out, cap, timeout_ms)` / `topsap.downlinkWait(timeoutMs)` |
| 通道关闭 | 断开或失败时停止 TUN 泵、关闭 fd | 核心 `VpnControl::stop` 关闭通道 |

约束：

- 单个 IP 包长度不超过 65535 字节，空包被拒绝
- 下行等待返回 0 表示超时；`-1` 表示参数或句柄错误
- 上行写入返回 0 表示通道未接通或已关闭

## 6. 平台消息（iOS）

宿主 → 扩展：

```json
{ "action": "invoke", "id": "123-1", "command": "connect", "args": { "form": {} } }
{ "action": "poll", "timeoutMs": 400 }
```

扩展 → 宿主：

```json
{ "ok": true }
{ "event": "{\"kind\":\"state\",\"state\":\"connected\",...}" }
{ "event": "{\"kind\":\"bridge_response\",\"id\":\"123-1\",\"ok\":true,\"data\":{...}}" }
```

- `invoke` 必须立即确认，核心调用在后台线程执行，结果通过事件队列返回
- `poll` 在扩展侧事件队列上等待最多 `timeoutMs`，超时返回 `{ "event": null }`

## 7. Android JNI 符号

Kotlin 类 `dev.topsap.mobile.NativeBridge` 的 `@JvmStatic external` 方法对应 Rust 导出：

- `Java_dev_topsap_mobile_NativeBridge_nativeCreate`
- `Java_dev_topsap_mobile_NativeBridge_nativeDestroy`
- `Java_dev_topsap_mobile_NativeBridge_nativeCall`
- `Java_dev_topsap_mobile_NativeBridge_nativePollEvent`
- `Java_dev_topsap_mobile_NativeBridge_nativeAttachVpn`
- `Java_dev_topsap_mobile_NativeBridge_nativeAttachVpnFailed`
- `Java_dev_topsap_mobile_NativeBridge_nativeVpnUplink`
- `Java_dev_topsap_mobile_NativeBridge_nativeVpnDownlinkWait`

Rust 在 `nativeCreate` 中通过 `JavaVM` 注册套接字保护器，回调 `dev/topsap/mobile/TopSapVpnService.protectSocket(I)Z`。

## 8. 新增命令检查清单

- [ ] `topsap-core/src/domain/dto.rs` 或对应领域函数已实现
- [ ] `topsap-ffi/src/commands.rs` 已添加分支与参数校验
- [ ] `ui/src/types/engine.ts`、`ui/src/lib/api.ts`、`ui/src/bridge/mock.ts` 已同步
- [ ] Android / iOS / Harmony 原生壳若需拦截或平台实现已同步
- [ ] `docs/BRIDGE.md` 已更新
- [ ] Rust 测试、前端 `tsc` 与 `npm test` 通过

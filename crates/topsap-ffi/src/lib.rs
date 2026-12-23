//! 面向移动原生壳的 FFI：JSON 命令分发、事件队列与 VPN 通道桥接。
//!
//! 原生壳通过 `topsap_create` 创建句柄，使用 `topsap_call` 调用命令，
//! 用 `topsap_poll_event` 拉取事件；VPN 配置事件到达后通过 `topsap_attach_vpn`
//! 接通内存包通道，再用 `topsap_vpn_uplink` / `topsap_vpn_downlink_wait`
//! 与系统 TUN 交换 IP 包。

#[cfg(target_os = "android")]
mod android;
mod commands;

use std::collections::VecDeque;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_void};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use tokio::sync::oneshot;
use topsap_core::domain::dto::EngineEvent;
use topsap_core::engine::{Engine, EventSink};
use topsap_core::platform::{
    ChannelTun, MemorySecretStore, TunIo, VpnConfig, VpnControl, VpnStartFuture, VpnStopFuture,
};

/// 引擎事件队列，供原生壳轮询取走
#[derive(Default)]
pub struct EventQueue {
    events: Mutex<VecDeque<String>>,
    ready: Condvar,
}

impl EventQueue {
    fn push_json(&self, text: String) {
        let mut events = self.events.lock().unwrap_or_else(|err| err.into_inner());
        if events.len() >= 4096 {
            events.pop_front();
        }
        events.push_back(text);
        self.ready.notify_all();
    }

    pub(crate) fn push_event(&self, event: EngineEvent) {
        if let Ok(text) = serde_json::to_string(&event) {
            self.push_json(text);
        }
    }

    pub fn poll(&self, timeout_ms: u32) -> Option<String> {
        let deadline = Duration::from_millis(u64::from(timeout_ms));
        let mut events = self.events.lock().unwrap_or_else(|err| err.into_inner());
        if events.is_empty() && !deadline.is_zero() {
            let (guard, _) = self
                .ready
                .wait_timeout(events, deadline)
                .unwrap_or_else(|err| err.into_inner());
            events = guard;
        }
        events.pop_front()
    }
}

impl EventSink for EventQueue {
    fn emit(&self, event: &EngineEvent) {
        if let Ok(text) = serde_json::to_string(event) {
            self.push_json(text);
        }
    }
}

struct PendingStart {
    tx: oneshot::Sender<Result<Arc<dyn TunIo>, String>>,
}

/// 原生壳 VPN 生命周期控制：向事件队列发出 VpnRequired 并等待原生壳接通通道
pub struct NativeVpnControl {
    events: Arc<EventQueue>,
    pending: Mutex<Option<PendingStart>>,
    active: Mutex<Option<Arc<ChannelTun>>>,
}

impl NativeVpnControl {
    pub fn new(events: Arc<EventQueue>) -> Self {
        Self {
            events,
            pending: Mutex::new(None),
            active: Mutex::new(None),
        }
    }

    fn lock_pending(&self) -> std::sync::MutexGuard<'_, Option<PendingStart>> {
        self.pending.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn lock_active(&self) -> std::sync::MutexGuard<'_, Option<Arc<ChannelTun>>> {
        self.active.lock().unwrap_or_else(|err| err.into_inner())
    }

    pub fn attach_channel(&self) -> Result<(), String> {
        let pending = self
            .lock_pending()
            .take()
            .ok_or_else(|| "当前没有等待中的 VPN 建立请求".to_string())?;
        let tun = ChannelTun::new();
        *self.lock_active() = Some(tun.clone());
        pending
            .tx
            .send(Ok(tun as Arc<dyn TunIo>))
            .map_err(|_| "VPN 建立请求已过期".to_string())
    }

    pub fn attach_failed(&self, error: String) {
        if let Some(pending) = self.lock_pending().take() {
            let _ = pending.tx.send(Err(error));
        }
    }

    pub fn push_uplink(&self, packet: Vec<u8>) -> bool {
        let active = self.lock_active().clone();
        match active {
            Some(tun) => tun.push_uplink(packet),
            None => false,
        }
    }

    pub fn wait_downlink(&self, timeout_ms: u32) -> Option<Vec<u8>> {
        let active = self.lock_active().clone();
        active.and_then(|tun| tun.wait_downlink(timeout_ms))
    }

    pub fn is_attached(&self) -> bool {
        self.lock_active().is_some()
    }
}

impl VpnControl for NativeVpnControl {
    fn start<'a>(&'a self, config: VpnConfig) -> VpnStartFuture<'a> {
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            {
                let mut pending = self.lock_pending();
                if pending.is_some() {
                    return Err("已有等待中的系统 VPN 建立请求".into());
                }
                *pending = Some(PendingStart { tx });
            }
            self.events.push_event(EngineEvent::VpnRequired { config });
            match tokio::time::timeout(Duration::from_secs(120), rx).await {
                Ok(Ok(result)) => result,
                Ok(Err(_)) => Err("系统 VPN 建立请求已取消".into()),
                Err(_) => {
                    *self.lock_pending() = None;
                    Err("建立系统 VPN 超时，请确认已授予 VPN 权限".into())
                }
            }
        })
    }

    fn stop<'a>(&'a self) -> VpnStopFuture<'a> {
        Box::pin(async move {
            let active = self.lock_active().take();
            if let Some(tun) = active {
                tun.close();
            }
            if let Some(pending) = self.lock_pending().take() {
                let _ = pending.tx.send(Err("系统 VPN 已取消".into()));
            }
        })
    }
}

/// 一次核心实例的全部状态
pub struct CoreHandle {
    pub(crate) data_dir: PathBuf,
    pub(crate) runtime: tokio::runtime::Runtime,
    pub(crate) engine: Arc<Engine>,
    pub(crate) events: Arc<EventQueue>,
    pub(crate) vpn: Arc<NativeVpnControl>,
    pub(crate) secrets: Arc<MemorySecretStore>,
}

impl CoreHandle {
    pub fn new(data_dir: PathBuf) -> Result<Self, String> {
        std::fs::create_dir_all(&data_dir).map_err(|e| format!("创建数据目录失败：{e}"))?;
        let events = Arc::new(EventQueue::default());
        let vpn = Arc::new(NativeVpnControl::new(events.clone()));
        let secrets = Arc::new(MemorySecretStore::new());
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("topsap-core")
            .build()
            .map_err(|e| format!("初始化核心运行时失败：{e}"))?;
        let engine = Engine::new(
            data_dir.clone(),
            vpn.clone(),
            secrets.clone(),
            events.clone(),
        );
        Ok(Self {
            data_dir,
            runtime,
            engine,
            events,
            vpn,
            secrets,
        })
    }
}

fn c_string(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .ok()
        .map(str::to_string)
}

fn into_c_string(value: String) -> *mut c_char {
    CString::new(value)
        .unwrap_or_else(|_| {
            CString::new("{\"ok\":false,\"error\":\"内部字符串包含空字符\"}").unwrap()
        })
        .into_raw()
}

/// 创建核心实例；`data_dir` 为 UTF-8 应用私有数据目录
///
/// # Safety
/// 调用方必须保证两个指针在调用期间有效，返回句柄需由 `topsap_destroy` 释放。
#[no_mangle]
pub unsafe extern "C" fn topsap_create(data_dir: *const c_char) -> *mut CoreHandle {
    let Some(dir) = c_string(data_dir) else {
        return std::ptr::null_mut();
    };
    match CoreHandle::new(PathBuf::from(dir)) {
        Ok(handle) => Box::into_raw(Box::new(handle)),
        Err(_) => std::ptr::null_mut(),
    }
}

/// 释放核心实例
///
/// # Safety
/// `handle` 必须来自 `topsap_create` 且尚未释放。
#[no_mangle]
pub unsafe extern "C" fn topsap_destroy(handle: *mut CoreHandle) {
    if !handle.is_null() {
        drop(Box::from_raw(handle));
    }
}

/// 调用 JSON 命令，返回 `{"ok":true,"data":...}` 或 `{"ok":false,"error":"..."}`
///
/// # Safety
/// 返回的字符串必须通过 `topsap_free_string` 释放。
#[no_mangle]
pub unsafe extern "C" fn topsap_call(
    handle: *mut CoreHandle,
    command: *const c_char,
    args_json: *const c_char,
) -> *mut c_char {
    let Some(handle) = handle.as_ref() else {
        return into_c_string(
            serde_json::json!({"ok": false, "error": "核心句柄为空"}).to_string(),
        );
    };
    let Some(command) = c_string(command) else {
        return into_c_string(serde_json::json!({"ok": false, "error": "命令为空"}).to_string());
    };
    let args = c_string(args_json).unwrap_or_else(|| "{}".to_string());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        handle.runtime.block_on(handle.dispatch(&command, &args))
    }))
    .unwrap_or_else(|_| Err("核心处理命令时发生内部错误".to_string()));
    let envelope = match result {
        Ok(data) => serde_json::json!({"ok": true, "data": data}),
        Err(error) => serde_json::json!({"ok": false, "error": error}),
    };
    into_c_string(envelope.to_string())
}

/// 阻塞拉取一个引擎事件，超时返回空指针
///
/// # Safety
/// 返回的字符串必须通过 `topsap_free_string` 释放。
#[no_mangle]
pub unsafe extern "C" fn topsap_poll_event(
    handle: *mut CoreHandle,
    timeout_ms: u32,
) -> *mut c_char {
    let Some(handle) = handle.as_ref() else {
        return std::ptr::null_mut();
    };
    match handle.events.poll(timeout_ms) {
        Some(event) => into_c_string(event),
        None => std::ptr::null_mut(),
    }
}

/// 接通当前等待中的系统 VPN，返回 1 表示成功
///
/// # Safety
/// `handle` 必须有效。
#[no_mangle]
pub unsafe extern "C" fn topsap_attach_vpn(handle: *mut CoreHandle) -> i32 {
    let Some(handle) = handle.as_ref() else {
        return 0;
    };
    if handle.vpn.attach_channel().is_ok() {
        1
    } else {
        0
    }
}

/// 通知核心系统 VPN 建立失败
///
/// # Safety
/// `handle` 与 `error` 必须有效。
#[no_mangle]
pub unsafe extern "C" fn topsap_attach_vpn_failed(
    handle: *mut CoreHandle,
    error: *const c_char,
) -> i32 {
    let Some(handle) = handle.as_ref() else {
        return 0;
    };
    let message = c_string(error).unwrap_or_else(|| "建立系统 VPN 失败".to_string());
    handle.vpn.attach_failed(message);
    1
}

/// 原生壳把从系统 TUN 读到的上行 IP 包写入核心
///
/// # Safety
/// `data` 必须指向 `len` 字节可读内存。
#[no_mangle]
pub unsafe extern "C" fn topsap_vpn_uplink(
    handle: *mut CoreHandle,
    data: *const u8,
    len: usize,
) -> i32 {
    let Some(handle) = handle.as_ref() else {
        return 0;
    };
    if data.is_null() || len == 0 || len > 65_535 {
        return 0;
    }
    let packet = std::slice::from_raw_parts(data, len).to_vec();
    if handle.vpn.push_uplink(packet) {
        1
    } else {
        0
    }
}

/// 原生壳等待并取出一个下行 IP 包，返回字节数；0 表示超时或无数据，-1 表示错误
///
/// # Safety
/// `out` 必须指向 `cap` 字节可写内存。
#[no_mangle]
pub unsafe extern "C" fn topsap_vpn_downlink_wait(
    handle: *mut CoreHandle,
    out: *mut u8,
    cap: usize,
    timeout_ms: u32,
) -> i32 {
    let Some(handle) = handle.as_ref() else {
        return -1;
    };
    if out.is_null() || cap == 0 {
        return -1;
    }
    let Some(packet) = handle.vpn.wait_downlink(timeout_ms) else {
        return 0;
    };
    if packet.len() > cap {
        return -1;
    }
    std::ptr::copy_nonoverlapping(packet.as_ptr(), out, packet.len());
    packet.len() as i32
}

/// 释放 FFI 返回的字符串
///
/// # Safety
/// `ptr` 必须为 `topsap_call` / `topsap_poll_event` 返回且尚未释放的指针。
#[no_mangle]
pub unsafe extern "C" fn topsap_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(CString::from_raw(ptr));
    }
}

/// 供原生壳安全释放 C 字符串的辅助封装
///
/// # Safety
/// 与 `topsap_free_string` 一致。
#[no_mangle]
pub unsafe extern "C" fn topsap_release(ptr: *mut c_void) {
    if !ptr.is_null() {
        drop(CString::from_raw(ptr as *mut c_char));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_handle(name: &str) -> CoreHandle {
        let dir = std::env::temp_dir().join(format!("topsap-ffi-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        CoreHandle::new(dir).unwrap()
    }

    #[test]
    fn 命令分发与事件队列可用() {
        let handle = temp_handle("commands");
        let result = handle
            .runtime
            .block_on(handle.dispatch("app_info", "{}"))
            .unwrap();
        assert!(result["platform"].is_string());
        assert!(handle
            .runtime
            .block_on(handle.dispatch("load_settings", "{}"))
            .is_ok());

        handle.events.push_event(EngineEvent::Log {
            line: "hello".into(),
        });
        let event = handle.events.poll(100).unwrap();
        assert!(event.contains("hello"));
    }

    #[test]
    fn vpn通道可接通并双向传输() {
        let handle = temp_handle("vpn");
        let vpn = handle.vpn.clone();
        let config = VpnConfig {
            gateway: "vpn.example.com".into(),
            gateway_ip: None,
            vip: "10.0.0.2".into(),
            vip_mask: "255.255.255.0".into(),
            dns1: "10.0.0.1".into(),
            dns2: String::new(),
            mtu: 1400,
            routes: vec![],
        };
        let start = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let control = handle.vpn.clone();
                let fut = control.start(config);
                tokio::time::timeout(Duration::from_secs(2), fut).await
            })
        });
        std::thread::sleep(Duration::from_millis(100));
        vpn.attach_channel().unwrap();
        let tunnel = start.join().unwrap().unwrap().unwrap();
        assert!(vpn.push_uplink(vec![0x45; 20]));
        assert!(tunnel.wait_readable(100));
        assert_eq!(tunnel.recv_packet().unwrap().len(), 20);
        assert!(tunnel.send_packet(&[0x45; 24]));
        assert_eq!(vpn.wait_downlink(100).unwrap().len(), 24);
    }
}

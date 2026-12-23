//! 移动端平台抽象：TUN 读写、VPN 生命周期、安全存储与配置类型。

use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// 一条需要交给系统 VPN 的 IPv4 路由
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VpnRoute {
    pub dest: String,
    pub mask: String,
    pub prefix: u8,
}

/// 原生壳建立系统 VPN 所需参数
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VpnConfig {
    pub gateway: String,
    #[serde(default)]
    pub gateway_ip: Option<String>,
    pub vip: String,
    pub vip_mask: String,
    pub dns1: String,
    pub dns2: String,
    pub mtu: u16,
    pub routes: Vec<VpnRoute>,
}

impl VpnConfig {
    pub fn normalized_dns(&self) -> Vec<String> {
        let mut out = Vec::new();
        for item in [&self.dns1, &self.dns2] {
            let value = item.trim();
            if !value.is_empty() && !out.iter().any(|existing| existing == value) {
                out.push(value.to_string());
            }
        }
        out
    }
}

/// 平台虚拟网卡抽象；实现必须支持并发读写与阻塞可读等待
pub trait TunIo: Send + Sync {
    /// 阻塞等待可读事件，返回 false 表示超时或已关闭
    fn wait_readable(&self, timeout_ms: u32) -> bool;
    /// 取一个从系统网络栈进入 VPN 的 IP 包；没有数据时返回 None
    fn recv_packet(&self) -> Option<Vec<u8>>;
    /// 把网关下行的 IP 包注入系统网络栈，失败返回 false
    fn send_packet(&self, packet: &[u8]) -> bool;
    /// 网卡或通道名称，仅用于日志与状态展示
    fn name(&self) -> String {
        "tun0".to_string()
    }
}

/// 启动系统 VPN 的异步返回类型
pub type VpnStartFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Arc<dyn TunIo>, String>> + Send + 'a>>;

/// 停止系统 VPN 的异步返回类型
pub type VpnStopFuture<'a> = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

/// 系统 VPN 控制抽象
pub trait VpnControl: Send + Sync {
    /// 按配置启动系统 VPN 并返回可读写的 TUN 通道
    fn start<'a>(&'a self, config: VpnConfig) -> VpnStartFuture<'a>;

    /// 释放系统 VPN 与 TUN 资源
    fn stop<'a>(&'a self) -> VpnStopFuture<'a>;
}

/// 凭据安全存储抽象；原生壳接入 Keystore / Keychain / HUKS
pub trait SecretStore: Send + Sync {
    fn save_password(&self, user: &str, password: &str) -> Result<(), String>;
    fn load_password(&self, user: &str) -> Option<String>;
    fn delete_password(&self, user: &str);
}

/// 仅用于测试或未接入安全存储时的内存实现
#[derive(Default)]
pub struct MemorySecretStore {
    entries: Mutex<std::collections::HashMap<String, String>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, std::collections::HashMap<String, String>> {
        self.entries.lock().unwrap_or_else(|err| err.into_inner())
    }
}

impl SecretStore for MemorySecretStore {
    fn save_password(&self, user: &str, password: &str) -> Result<(), String> {
        self.lock().insert(user.to_string(), password.to_string());
        Ok(())
    }

    fn load_password(&self, user: &str) -> Option<String> {
        self.lock().get(user).cloned()
    }

    fn delete_password(&self, user: &str) {
        self.lock().remove(user);
    }
}

#[derive(Default)]
struct ChannelState {
    uplink: VecDeque<Vec<u8>>,
    downlink: VecDeque<Vec<u8>>,
    closed: bool,
}

/// 用内存队列实现的双向 IP 包通道，供 FFI / 测试与原生壳桥接
pub struct ChannelTun {
    state: Mutex<ChannelState>,
    uplink_ready: Condvar,
    downlink_ready: Condvar,
}

impl fmt::Debug for ChannelTun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let state = self.lock();
        f.debug_struct("ChannelTun")
            .field("uplink", &state.uplink.len())
            .field("downlink", &state.downlink.len())
            .field("closed", &state.closed)
            .finish()
    }
}

impl ChannelTun {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(ChannelState::default()),
            uplink_ready: Condvar::new(),
            downlink_ready: Condvar::new(),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ChannelState> {
        self.state.lock().unwrap_or_else(|err| err.into_inner())
    }

    /// 原生壳把从系统 TUN 读到的上行包写入通道
    pub fn push_uplink(&self, packet: Vec<u8>) -> bool {
        if packet.is_empty() {
            return false;
        }
        let mut state = self.lock();
        if state.closed {
            return false;
        }
        state.uplink.push_back(packet);
        self.uplink_ready.notify_one();
        true
    }

    /// 原生壳取一个待写入系统 TUN 的下行包
    pub fn take_downlink(&self) -> Option<Vec<u8>> {
        self.lock().downlink.pop_front()
    }

    /// 原生壳带超时等待下行包
    pub fn wait_downlink(&self, timeout_ms: u32) -> Option<Vec<u8>> {
        let deadline = Duration::from_millis(u64::from(timeout_ms));
        let mut state = self.lock();
        if state.downlink.is_empty() && !state.closed {
            let (guard, _) = self
                .downlink_ready
                .wait_timeout(state, deadline)
                .unwrap_or_else(|err| err.into_inner());
            state = guard;
        }
        state.downlink.pop_front()
    }

    pub fn close(&self) {
        let mut state = self.lock();
        state.closed = true;
        self.uplink_ready.notify_all();
        self.downlink_ready.notify_all();
    }

    pub fn is_closed(&self) -> bool {
        self.lock().closed
    }

    pub fn pending_uplink(&self) -> usize {
        self.lock().uplink.len()
    }

    pub fn pending_downlink(&self) -> usize {
        self.lock().downlink.len()
    }
}

impl TunIo for ChannelTun {
    fn wait_readable(&self, timeout_ms: u32) -> bool {
        let deadline = Duration::from_millis(u64::from(timeout_ms));
        let mut state = self.lock();
        if state.uplink.is_empty() && !state.closed {
            let (guard, _) = self
                .uplink_ready
                .wait_timeout(state, deadline)
                .unwrap_or_else(|err| err.into_inner());
            state = guard;
        }
        !state.uplink.is_empty()
    }

    fn recv_packet(&self) -> Option<Vec<u8>> {
        self.lock().uplink.pop_front()
    }

    fn send_packet(&self, packet: &[u8]) -> bool {
        if packet.is_empty() {
            return false;
        }
        let mut state = self.lock();
        if state.closed {
            return false;
        }
        state.downlink.push_back(packet.to_vec());
        self.downlink_ready.notify_one();
        true
    }

    fn name(&self) -> String {
        "channel0".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 通道双向收发并支持超时等待() {
        let tun = ChannelTun::new();
        assert!(!tun.wait_readable(10));
        assert!(tun.push_uplink(vec![0x45; 20]));
        assert!(tun.wait_readable(10));
        assert_eq!(tun.recv_packet().unwrap().len(), 20);
        assert!(tun.send_packet(&[0x45; 24]));
        assert_eq!(tun.wait_downlink(10).unwrap().len(), 24);
        assert!(tun.take_downlink().is_none());
    }

    #[test]
    fn 关闭后拒绝新包() {
        let tun = ChannelTun::new();
        tun.close();
        assert!(!tun.push_uplink(vec![1]));
        assert!(!tun.send_packet(&[1]));
    }

    #[test]
    fn vpn配置去重空dns() {
        let config = VpnConfig {
            gateway: "vpn.example.com".into(),
            gateway_ip: None,
            vip: "10.0.0.2".into(),
            vip_mask: "255.255.255.0".into(),
            dns1: "10.0.0.1".into(),
            dns2: "10.0.0.1".into(),
            mtu: 1400,
            routes: vec![VpnRoute {
                dest: "10.0.0.0".into(),
                mask: "255.0.0.0".into(),
                prefix: 8,
            }],
        };
        assert_eq!(config.normalized_dns(), vec!["10.0.0.1".to_string()]);
    }

    #[test]
    fn 内存凭据存储可读写删除() {
        let store = MemorySecretStore::new();
        assert!(store.load_password("u").is_none());
        store.save_password("u", "p").unwrap();
        assert_eq!(store.load_password("u").as_deref(), Some("p"));
        store.delete_password("u");
        assert!(store.load_password("u").is_none());
    }
}

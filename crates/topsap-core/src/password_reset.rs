//! 记录「忘记密码重置成功」的短暂标记，登录时用于尝试刷新密码有效期。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const WINDOW_SECS: u64 = 7 * 24 * 60 * 60;
const RETAIN_SECS: u64 = 30 * 24 * 60 * 60;
const FILE_NAME: &str = "password_reset.json";

#[derive(Debug, Default, Serialize, Deserialize)]
struct Store {
    #[serde(default)]
    entries: HashMap<String, u64>,
}

fn key(host: &str, port: u16, user: &str) -> String {
    format!(
        "{}:{}:{}",
        host.trim().to_ascii_lowercase(),
        port,
        user.trim()
    )
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_secs())
        .unwrap_or(0)
}

fn is_recent(timestamp: u64, now: u64) -> bool {
    timestamp > 0 && now.saturating_sub(timestamp) <= WINDOW_SECS
}

fn file_path(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

fn load(dir: &Path) -> Store {
    std::fs::read_to_string(file_path(dir))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save(dir: &Path, store: &Store) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建密码标记目录失败：{e}"))?;
    let text =
        serde_json::to_string_pretty(store).map_err(|e| format!("序列化密码标记失败：{e}"))?;
    std::fs::write(file_path(dir), text).map_err(|e| format!("写入密码标记失败：{e}"))
}

/// 忘记密码重置成功后调用
pub fn mark(dir: &Path, host: &str, port: u16, user: &str) -> Result<(), String> {
    let mut store = load(dir);
    let now = now_secs();
    store
        .entries
        .retain(|_, timestamp| now.saturating_sub(*timestamp) <= RETAIN_SECS);
    store.entries.insert(key(host, port, user), now);
    save(dir, &store)
}

/// 是否存在仍在窗口内的重置标记
pub fn recent(dir: &Path, host: &str, port: u16, user: &str) -> bool {
    let store = load(dir);
    store
        .entries
        .get(&key(host, port, user))
        .copied()
        .is_some_and(|timestamp| is_recent(timestamp, now_secs()))
}

/// 成功登录或正常改密后清除标记
pub fn clear(dir: &Path, host: &str, port: u16, user: &str) {
    let mut store = load(dir);
    if store.entries.remove(&key(host, port, user)).is_some() {
        let _ = save(dir, &store);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 标记键_主机不区分大小写() {
        assert_eq!(
            key("VPN.Example.com", 443, " Alice "),
            "vpn.example.com:443:Alice"
        );
    }

    #[test]
    fn 重置窗口判断() {
        assert!(is_recent(100, 100));
        assert!(is_recent(100, 100 + WINDOW_SECS));
        assert!(!is_recent(100, 101 + WINDOW_SECS));
        assert!(!is_recent(0, 100));
    }

    #[test]
    fn 标记读写与清除() {
        let dir = std::env::temp_dir().join(format!("topsap-core-reset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!recent(&dir, "vpn.example.com", 443, "alice"));
        mark(&dir, "vpn.example.com", 443, "alice").unwrap();
        assert!(recent(&dir, "VPN.EXAMPLE.COM", 443, "alice"));
        clear(&dir, "vpn.example.com", 443, "alice");
        assert!(!recent(&dir, "vpn.example.com", 443, "alice"));
        let _ = std::fs::remove_dir_all(dir);
    }
}

//! 连接配置：多网关配置的增删改查与导入导出。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::auth::model::is_ipv4;

const MAX_NAME_LEN: usize = 64;
const MAX_LINES: usize = 16;
const MAX_TIMEOUT_SECS: u32 = 60;
const FILE_NAME: &str = "connections.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionProfile {
    pub name: String,
    #[serde(default = "default_login_way")]
    pub login_way: String,
    #[serde(default)]
    pub connect_type: u8,
    #[serde(default)]
    pub connect_select: bool,
    #[serde(default = "default_timeout")]
    pub connect_timeout: u32,
    #[serde(default)]
    pub lines: Vec<String>,
}

fn default_login_way() -> String {
    "pwd".to_string()
}

fn default_timeout() -> u32 {
    3
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProfileStore {
    #[serde(default)]
    pub active: String,
    #[serde(default)]
    pub connections: Vec<ConnectionProfile>,
}

impl ConnectionProfile {
    pub fn validate(&self) -> Result<(), String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("连接名称不能为空".into());
        }
        if name.chars().count() > MAX_NAME_LEN {
            return Err(format!("连接名称过长（最多 {MAX_NAME_LEN} 个字符）"));
        }
        if name.contains([',', '&', '"', '\'', '%', '<', '>']) {
            return Err("连接名称不能包含 , & \" ' % < > 等字符".into());
        }
        if !matches!(self.connect_type, 0..=2) {
            return Err("连接模式必须是 0（单线路）、1（多线路优选）或 2（多线路备份）".into());
        }
        if self.connect_timeout == 0 || self.connect_timeout > MAX_TIMEOUT_SECS {
            return Err(format!("检测超时必须在 1-{MAX_TIMEOUT_SECS} 秒之间"));
        }
        if self.lines.is_empty() {
            return Err("地址列表至少需要一条记录".into());
        }
        if self.lines.len() > MAX_LINES {
            return Err(format!("地址列表最多 {MAX_LINES} 条"));
        }
        for line in &self.lines {
            parse_line(line)?;
        }
        Ok(())
    }

    pub fn first_line(&self) -> Option<(String, u16)> {
        self.lines.first().and_then(|line| parse_line(line).ok())
    }
}

/// 解析 `host:port`，IPv6 使用 `[addr]:port`
pub fn parse_line(line: &str) -> Result<(String, u16), String> {
    let text = line.trim();
    if text.is_empty() {
        return Err("地址不能为空".into());
    }

    let (host, port_text) = if let Some(rest) = text.strip_prefix('[') {
        let (host, tail) = rest
            .split_once(']')
            .ok_or_else(|| format!("地址「{text}」缺少 ]"))?;
        let port_text = tail
            .strip_prefix(':')
            .ok_or_else(|| format!("地址「{text}」缺少端口"))?;
        (host.to_string(), port_text.to_string())
    } else {
        let (host, port_text) = text
            .rsplit_once(':')
            .ok_or_else(|| format!("地址「{text}」缺少端口，格式应为 host:port"))?;
        (host.to_string(), port_text.to_string())
    };

    if host.is_empty() {
        return Err(format!("地址「{text}」缺少主机名"));
    }
    if !is_ipv4(&host) && !is_valid_hostname(&host) && !host.contains(':') {
        return Err(format!("地址「{text}」的主机名不合法"));
    }
    let port: u16 = port_text
        .parse()
        .map_err(|_| format!("地址「{text}」的端口不是有效数字"))?;
    if port == 0 {
        return Err(format!("地址「{text}」的端口必须在 1-65535 之间"));
    }
    Ok((host, port))
}

fn is_valid_hostname(host: &str) -> bool {
    if host.len() > 255 {
        return false;
    }
    host.split('.').all(|part| {
        !part.is_empty()
            && part.len() <= 63
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

fn store_path(dir: &Path) -> PathBuf {
    dir.join(FILE_NAME)
}

pub fn load(dir: &Path) -> ProfileStore {
    let Ok(text) = std::fs::read_to_string(store_path(dir)) else {
        return ProfileStore::default();
    };
    let mut store: ProfileStore = serde_json::from_str(&text).unwrap_or_default();
    store.connections.retain(|item| item.validate().is_ok());
    if !store
        .connections
        .iter()
        .any(|item| item.name == store.active)
    {
        store.active = store
            .connections
            .first()
            .map(|item| item.name.clone())
            .unwrap_or_default();
    }
    store
}

pub fn save(dir: &Path, store: &ProfileStore) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("创建配置目录失败：{e}"))?;
    let text =
        serde_json::to_string_pretty(store).map_err(|e| format!("序列化连接配置失败：{e}"))?;
    std::fs::write(store_path(dir), text).map_err(|e| format!("写入连接配置失败：{e}"))
}

pub fn upsert(dir: &Path, profile: ConnectionProfile) -> Result<ConnectionProfile, String> {
    profile.validate()?;
    let mut store = load(dir);
    let name = profile.name.trim().to_string();
    let mut profile = profile;
    profile.name = name.clone();
    profile.login_way = if profile.login_way.trim().is_empty() {
        "pwd".to_string()
    } else {
        profile.login_way.trim().to_string()
    };

    match store.connections.iter_mut().find(|item| item.name == name) {
        Some(existing) => *existing = profile.clone(),
        None => store.connections.push(profile.clone()),
    }
    if store.active.is_empty() {
        store.active = name;
    }
    save(dir, &store)?;
    Ok(profile)
}

pub fn remove(dir: &Path, name: &str) -> Result<(), String> {
    let mut store = load(dir);
    store.connections.retain(|item| item.name != name);
    if store.active == name {
        store.active = store
            .connections
            .first()
            .map(|item| item.name.clone())
            .unwrap_or_default();
    }
    save(dir, &store)
}

pub fn set_active(dir: &Path, name: &str) -> Result<(), String> {
    let mut store = load(dir);
    if !store.connections.iter().any(|item| item.name == name) {
        return Err(format!("连接配置「{name}」不存在"));
    }
    store.active = name.to_string();
    save(dir, &store)
}

pub fn clear(dir: &Path) -> Result<(), String> {
    save(dir, &ProfileStore::default())
}

/// 从 JSON 文件导入，同名覆盖；支持 ProfileStore 或纯数组两种格式
pub fn import_from_file(dir: &Path, path: &Path) -> Result<usize, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("读取配置文件失败：{e}"))?;
    let imported: Vec<ConnectionProfile> = match serde_json::from_str::<ProfileStore>(&text) {
        Ok(store) if !store.connections.is_empty() => store.connections,
        _ => serde_json::from_str::<Vec<ConnectionProfile>>(&text)
            .map_err(|e| format!("配置文件格式不正确：{e}"))?,
    };

    let mut valid = Vec::new();
    for profile in imported {
        profile
            .validate()
            .map_err(|e| format!("配置「{}」不合法：{e}", profile.name))?;
        valid.push(profile);
    }
    if valid.is_empty() {
        return Err("配置文件中没有可导入的连接".into());
    }

    let mut store = load(dir);
    for profile in &valid {
        match store
            .connections
            .iter_mut()
            .find(|item| item.name == profile.name)
        {
            Some(existing) => *existing = profile.clone(),
            None => store.connections.push(profile.clone()),
        }
    }
    if store.active.is_empty() {
        store.active = valid[0].name.clone();
    }
    save(dir, &store)?;
    Ok(valid.len())
}

/// 导出全部连接配置到 JSON 文件
pub fn export_to_file(dir: &Path, path: &Path) -> Result<usize, String> {
    let store = load(dir);
    if store.connections.is_empty() {
        return Err("当前没有可导出的连接配置".into());
    }
    let text =
        serde_json::to_string_pretty(&store).map_err(|e| format!("序列化连接配置失败：{e}"))?;
    std::fs::write(path, text).map_err(|e| format!("写入配置文件失败：{e}"))?;
    Ok(store.connections.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(lines: Vec<&str>) -> ConnectionProfile {
        ConnectionProfile {
            name: "办公室".to_string(),
            login_way: "pwd".to_string(),
            connect_type: 1,
            connect_select: true,
            connect_timeout: 3,
            lines: lines.into_iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn 解析地址_域名与端口() {
        let (host, port) = parse_line("vpn.example.com:8443").unwrap();
        assert_eq!(host, "vpn.example.com");
        assert_eq!(port, 8443);
    }

    #[test]
    fn 解析地址_ipv4与ipv6() {
        assert_eq!(
            parse_line("192.0.2.10:443").unwrap(),
            ("192.0.2.10".to_string(), 443)
        );
        assert_eq!(
            parse_line("[2001:db8::1]:8443").unwrap(),
            ("2001:db8::1".to_string(), 8443)
        );
    }

    #[test]
    fn 解析地址_错误输入() {
        assert!(parse_line("vpn.example.com").is_err());
        assert!(parse_line("vpn.example.com:0").is_err());
        assert!(parse_line("vpn.example.com:70000").is_err());
    }

    #[test]
    fn 校验_合法配置() {
        assert!(profile(vec!["vpn.example.com:8443"]).validate().is_ok());
    }

    #[test]
    fn 校验_名称与参数非法() {
        let mut p = profile(vec!["vpn.example.com:8443"]);
        p.name = "  ".to_string();
        assert!(p.validate().is_err());
        p.name = "a,b".to_string();
        assert!(p.validate().is_err());
        p.name = "办公室".to_string();
        p.connect_type = 3;
        assert!(p.validate().is_err());
        p.connect_type = 1;
        p.connect_timeout = 0;
        assert!(p.validate().is_err());
        p.connect_timeout = 61;
        assert!(p.validate().is_err());
        p.connect_timeout = 3;
        p.lines = vec![];
        assert!(p.validate().is_err());
    }

    #[test]
    fn 首选线路() {
        let p = profile(vec!["vpn1.example.com:8443", "vpn2.example.com:8443"]);
        assert_eq!(p.first_line(), Some(("vpn1.example.com".to_string(), 8443)));
    }

    #[test]
    fn 配置增删改与激活往返() {
        let dir = std::env::temp_dir().join(format!("topsap-core-profiles-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        upsert(&dir, profile(vec!["vpn1.example.com:8443"])).unwrap();
        let mut second = profile(vec!["vpn2.example.com:8443"]);
        second.name = "出差".to_string();
        upsert(&dir, second).unwrap();
        let store = load(&dir);
        assert_eq!(store.connections.len(), 2);
        assert_eq!(store.active, "办公室");
        assert_eq!(store.connections[1].lines[0], "vpn2.example.com:8443");

        let mut updated = profile(vec!["vpn3.example.com:8443"]);
        updated.name = "办公室".to_string();
        upsert(&dir, updated).unwrap();
        assert_eq!(load(&dir).connections[0].lines[0], "vpn3.example.com:8443");

        remove(&dir, "办公室").unwrap();
        assert_eq!(load(&dir).active, "出差");
        remove(&dir, "出差").unwrap();
        assert!(load(&dir).connections.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}

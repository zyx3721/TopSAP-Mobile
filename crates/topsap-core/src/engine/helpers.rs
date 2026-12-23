//! 引擎辅助函数：线路选择、延迟探测、摘要生成与重连退避。

use std::net::IpAddr;
use std::time::{Duration, Instant};

use crate::auth::model::LoginSession;
use crate::auth::{AuthClient, AuthParam, RouteEntry};
use crate::domain::dto::{LineProbeDto, LoginForm, LoginInfoDto, ResourceDto, SessionSummary};
use crate::engine::{RECONNECT_BASE_DELAY, RECONNECT_MAX_DELAY};

/// 登录时缓存的网关 IP；缺失或格式非法时返回 None
pub(crate) fn cached_gateway_ip(session: &LoginSession) -> Option<IpAddr> {
    session
        .gateway_ip
        .as_deref()
        .and_then(|value| value.parse().ok())
}

pub(crate) fn login_err_key(host: &str, port: u16, user: &str) -> String {
    format!(
        "{}:{}:{}",
        host.trim().to_ascii_lowercase(),
        port,
        user.trim()
    )
}

/// 组装候选线路：优先使用 profiles 地址列表，否则回退到表单中的网关
pub(crate) fn build_candidates(form: &LoginForm) -> Vec<(String, u16)> {
    let mut out = Vec::new();
    for line in &form.lines {
        if let Ok((host, port)) = crate::profiles::parse_line(line) {
            out.push((host, port));
        }
    }
    if out.is_empty() {
        out.push((form.gateway.clone(), form.port_or_default()));
    }
    out
}

/// 按连接模式选择线路：0 单线路、1 并发优选、2 顺序备份
pub(crate) async fn select_line(
    candidates: &[(String, u16)],
    connect_type: u8,
    timeout_secs: u32,
) -> Result<(String, u16, AuthParam, String), String> {
    if candidates.is_empty() {
        return Err("没有可用的网关地址".into());
    }
    if connect_type == 0 || candidates.len() == 1 {
        let (host, port) = candidates[0].clone();
        let (param, cookie) = probe_line(&host, port, timeout_secs).await?;
        return Ok((host, port, param, cookie));
    }
    if connect_type == 2 {
        let mut last_error = String::new();
        for (host, port) in candidates {
            match probe_line(host, *port, timeout_secs).await {
                Ok((param, cookie)) => return Ok((host.clone(), *port, param, cookie)),
                Err(err) => last_error = err,
            }
        }
        return Err(format!("所有线路均不可用：{last_error}"));
    }

    let mut tasks = tokio::task::JoinSet::new();
    for (host, port) in candidates.iter().cloned() {
        let timeout = timeout_secs;
        tasks.spawn(async move {
            let result = probe_line(&host, port, timeout).await;
            (host, port, result)
        });
    }
    while let Some(joined) = tasks.join_next().await {
        if let Ok((host, port, Ok((param, cookie)))) = joined {
            tasks.abort_all();
            return Ok((host, port, param, cookie));
        }
    }
    Err("所有线路均不可用".into())
}

pub(crate) async fn probe_line(
    host: &str,
    port: u16,
    timeout_secs: u32,
) -> Result<(AuthParam, String), String> {
    let mut auth = AuthClient::new(host, port, String::new(), String::new());
    let limit = Duration::from_secs(u64::from(timeout_secs.max(1)));
    match tokio::time::timeout(limit, auth.probe()).await {
        Ok(Ok(param)) => Ok((param, auth.cookie().unwrap_or_default().to_string())),
        Ok(Err(err)) => Err(err.user_message()),
        Err(_) => Err(format!(
            "网关探测超时（{timeout_secs} 秒），请检查网络连接或端口是否正确"
        )),
    }
}

/// 并发探测候选线路，返回延迟排序结果，供手动选择线路使用
pub async fn probe_lines(lines: Vec<String>, timeout_secs: u32) -> Vec<LineProbeDto> {
    let mut tasks = tokio::task::JoinSet::new();
    for line in lines {
        let limit = timeout_secs;
        tasks.spawn(async move {
            let started = Instant::now();
            match crate::profiles::parse_line(&line) {
                Ok((host, port)) => match probe_line(&host, port, limit).await {
                    Ok(_) => LineProbeDto {
                        line,
                        host,
                        port,
                        latency_ms: started.elapsed().as_millis().min(u128::from(u32::MAX)) as u32,
                        ok: true,
                        error: None,
                    },
                    Err(error) => LineProbeDto {
                        line,
                        host,
                        port,
                        latency_ms: started.elapsed().as_millis().min(u128::from(u32::MAX)) as u32,
                        ok: false,
                        error: Some(error),
                    },
                },
                Err(error) => LineProbeDto {
                    line,
                    host: String::new(),
                    port: 0,
                    latency_ms: 0,
                    ok: false,
                    error: Some(error),
                },
            }
        });
    }
    let mut out = Vec::new();
    while let Some(joined) = tasks.join_next().await {
        if let Ok(item) = joined {
            out.push(item);
        }
    }
    out.sort_by_key(|item| (!item.ok, item.latency_ms));
    out
}

pub(crate) fn summary(session: &LoginSession) -> SessionSummary {
    SessionSummary {
        user: session.user_name.clone(),
        vip: session.vip.clone(),
        mask: session.vip_mask.clone(),
        dns1: session.dns1.clone(),
        dns2: session.dns2.clone(),
        routes: session.routes.len(),
        hosts: session.hosts.len(),
        acl: session.acl.len(),
        tunnel_type: session.tunnel_type,
        gateway: session.gateway.clone(),
        port: session.port,
        gateway_version: session.gateway_version.clone(),
        login_info: LoginInfoDto {
            current_ip: session.login_info.current_ip.clone(),
            current_time: session.login_info.current_time.clone(),
            previous_ip: session.login_info.previous_ip.clone(),
            previous_time: session.login_info.previous_time.clone(),
            failed_ip: session.login_info.failed_ip.clone(),
            failed_time: session.login_info.failed_time.clone(),
        },
        resources: session
            .resources
            .iter()
            .map(|item| ResourceDto {
                name: item.name.clone(),
                url: item.url.clone(),
                group: item.group.clone(),
                module: item.module.clone(),
            })
            .collect(),
    }
}

/// 读取 IPv4 头的协议字段；非 IPv4 或长度不足时返回 None
pub(crate) fn ipv4_protocol(packet: &[u8]) -> Option<u8> {
    if packet.len() < 20 || packet[0] >> 4 != 4 {
        return None;
    }
    let header_len = usize::from(packet[0] & 0x0f) * 4;
    if header_len < 20 || packet.len() < header_len {
        return None;
    }
    Some(packet[9])
}

/// DNS 是否落在本次注入的资源路由内
pub(crate) fn route_covers_ip(routes: &[RouteEntry], ip: IpAddr) -> bool {
    let IpAddr::V4(target) = ip else {
        return false;
    };
    let target = u32::from(target);
    routes.iter().any(|route| {
        let Ok(dest) = route.dest.parse::<std::net::Ipv4Addr>() else {
            return false;
        };
        let prefix = route.prefix.min(32);
        let mask = if prefix == 0 {
            0
        } else {
            u32::MAX << (32 - u32::from(prefix))
        };
        u32::from(dest) & mask == target & mask
    })
}

/// 从门户资源 URL 提取用于 DNS 查询的主机名；IP 或空值返回 None
fn resource_host(url: &str) -> Option<String> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    let host = host.split(':').next()?.trim().trim_end_matches('.');
    if host.is_empty() || host.parse::<IpAddr>().is_ok() {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

/// 探活查询名优先取门户资源的内网域名，取不到时回退示例域名
pub(crate) fn probe_name(session: &LoginSession) -> String {
    session
        .resources
        .iter()
        .filter_map(|item| resource_host(&item.url))
        .find(|host| host.contains('.'))
        .unwrap_or_else(|| crate::session::probe::FALLBACK_NAME.to_string())
}

/// 指数退避的基础间隔：第 n 次为 2 * 2^(n-1) 秒，封顶 60 秒
pub(crate) fn reconnect_backoff(attempt: u32) -> Duration {
    let exponent = attempt.saturating_sub(1).min(6);
    let seconds = RECONNECT_BASE_DELAY
        .as_secs()
        .saturating_mul(1u64 << exponent);
    Duration::from_secs(seconds.min(RECONNECT_MAX_DELAY.as_secs()))
}

/// 在基础退避上加入正负 20% 抖动，避免同一时刻集中重连
pub(crate) fn reconnect_delay(attempt: u32) -> Duration {
    let base = reconnect_backoff(attempt);
    let millis = base.as_millis() as u64;
    let spread = millis / 5;
    if spread == 0 {
        return base;
    }
    let offset = rand::random::<u64>() % (spread + 1);
    let jittered = if rand::random::<bool>() {
        millis.saturating_sub(offset)
    } else {
        millis.saturating_add(offset)
    };
    Duration::from_millis(jittered.max(500))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::model::{LoginSession, ResourceEntry};

    #[test]
    fn 解析_ipv4_协议字段() {
        let mut packet = vec![0u8; 20];
        packet[0] = 0x45;
        packet[9] = 6;
        assert_eq!(ipv4_protocol(&packet), Some(6));
        packet[0] = 0x60;
        assert_eq!(ipv4_protocol(&packet), None);
        assert_eq!(ipv4_protocol(&[0x45; 10]), None);
    }

    #[test]
    fn 重连退避按两倍增长并封顶() {
        assert_eq!(reconnect_backoff(1), Duration::from_secs(2));
        assert_eq!(reconnect_backoff(2), Duration::from_secs(4));
        assert_eq!(reconnect_backoff(5), Duration::from_secs(32));
        assert_eq!(reconnect_backoff(6), Duration::from_secs(60));
        assert_eq!(reconnect_backoff(99), Duration::from_secs(60));
    }

    #[test]
    fn 重连抖动保持在正负二十百分比内() {
        for attempt in 1..=8 {
            let base = reconnect_backoff(attempt).as_millis() as u64;
            let delay = reconnect_delay(attempt).as_millis() as u64;
            let min = (base - base / 5).max(500);
            let max = base + base / 5;
            assert!(
                delay >= min && delay <= max,
                "attempt={attempt} delay={delay}"
            );
        }
    }

    #[test]
    fn dns_是否落在资源路由内() {
        let routes = vec![RouteEntry {
            dest: "10.0.0.0".into(),
            mask: "255.0.0.0".into(),
            prefix: 8,
        }];
        assert!(route_covers_ip(&routes, "10.1.2.3".parse().unwrap()));
        assert!(!route_covers_ip(&routes, "192.168.1.1".parse().unwrap()));
        assert!(!route_covers_ip(&routes, "::1".parse().unwrap()));
    }

    #[test]
    fn 非法路由目标不参与匹配() {
        let routes = vec![RouteEntry {
            dest: "not-an-ip".into(),
            mask: "255.0.0.0".into(),
            prefix: 8,
        }];
        assert!(!route_covers_ip(&routes, "10.1.2.3".parse().unwrap()));
    }

    #[test]
    fn 从资源_url_提取查询域名() {
        assert_eq!(
            resource_host("https://App.Example.com:8443/path"),
            Some("app.example.com".to_string())
        );
        assert_eq!(resource_host("http://192.168.1.10/"), None);
        assert_eq!(resource_host(""), None);
    }

    #[test]
    fn 探活名优先资源域名并回退示例域名() {
        let mut session = LoginSession::default();
        assert_eq!(probe_name(&session), crate::session::probe::FALLBACK_NAME);
        session.resources.push(ResourceEntry {
            url: "https://intra.example.com/".into(),
            ..ResourceEntry::default()
        });
        assert_eq!(probe_name(&session), "intra.example.com");
    }

    #[test]
    fn 候选线路优先表单地址列表() {
        let form = LoginForm {
            gateway: "vpn.example.com".into(),
            port: Some(443),
            user: "u".into(),
            password: "p".into(),
            remember: false,
            lines: vec!["a.example.com:8443".into(), "bad".into()],
            connect_type: 1,
            connect_timeout: 3,
        };
        assert_eq!(
            build_candidates(&form),
            vec![("a.example.com".to_string(), 8443)]
        );
    }
}

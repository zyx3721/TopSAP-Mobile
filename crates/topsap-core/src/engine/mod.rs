//! 移动端连接生命周期编排：登录 → 系统 VPN → 隧道 → 数据泵 → 断开与重连。

mod connection;
mod helpers;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::auth::error::password_change_message;
use crate::auth::{AuthClient, AuthError, LoginSession, RouteEntry};
use crate::domain::dto::{EngineEvent, LoginForm, SessionSummary, StatsDto};
use crate::platform::{SecretStore, TunIo, VpnConfig, VpnControl, VpnRoute};
use crate::session::health::{HealthIssue, HealthSample};
use crate::session::state::Phase;
use crate::tunnel::TunnelHandle;
use crate::{password_reset, settings};

pub use helpers::probe_lines;

pub(crate) const CAPTCHA_TIMEOUT: Duration = Duration::from_secs(120);
pub(crate) const SMS_TIMEOUT: Duration = Duration::from_secs(300);
pub(crate) const RECONNECT_BASE_DELAY: Duration = Duration::from_secs(2);
pub(crate) const RECONNECT_MAX_DELAY: Duration = Duration::from_secs(60);
pub(crate) const GATEWAY_RESOLVE_TIMEOUT: Duration = Duration::from_secs(3);
pub(crate) const HEALTH_RECONNECT_MAX: u32 = 3;
pub(crate) const HEALTH_VERIFY_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const HEALTH_RECOVERY_COOLDOWN: Duration = Duration::from_secs(90);
pub(crate) const HEALTH_RECOVERY_WINDOW: Duration = Duration::from_secs(600);
pub(crate) const HEALTH_RECOVERY_LIMIT: u32 = 3;
pub(crate) const PROBE_INTERVAL: Duration = Duration::from_secs(30);
pub(crate) const PROBE_BIND_RETRIES: u32 = 6;
pub(crate) const PROBE_BIND_RETRY_DELAY: Duration = Duration::from_secs(5);
pub(crate) const HEALTH_FAIL_MESSAGE: &str = "网关未恢复数据转发，请重新登录";

/// 引擎事件输出口：由 FFI 或测试实现
pub trait EventSink: Send + Sync {
    fn emit(&self, event: &EngineEvent);
}

pub(crate) struct Inner {
    pub(crate) phase: Phase,
    pub(crate) detail: String,
    pub(crate) session: Option<LoginSession>,
    pub(crate) session_cookie: Option<String>,
    pub(crate) login_user: String,
    pub(crate) tunnel: Option<TunnelHandle>,
    pub(crate) tun: Option<Arc<dyn TunIo>>,
    pub(crate) tun_generation: u64,
    pub(crate) started_at: Option<Instant>,
    pub(crate) user_disconnect: bool,
    pub(crate) abnormal_disconnect: bool,
    pub(crate) cancel: CancellationToken,
    pub(crate) tunnel_task: Option<JoinHandle<()>>,
    pub(crate) tasks: Vec<JoinHandle<()>>,
    pub(crate) reader_stop: Option<Arc<AtomicBool>>,
    pub(crate) reader_handle: Option<std::thread::JoinHandle<()>>,
    pub(crate) pending_sms: Option<PendingSms>,
    pub(crate) routes_catalog: Vec<RouteEntry>,
}

impl Inner {
    fn new() -> Self {
        Self {
            phase: Phase::Idle,
            detail: String::new(),
            session: None,
            session_cookie: None,
            login_user: String::new(),
            tunnel: None,
            tun: None,
            tun_generation: 0,
            started_at: None,
            user_disconnect: false,
            abnormal_disconnect: false,
            cancel: CancellationToken::new(),
            tunnel_task: None,
            tasks: Vec::new(),
            reader_stop: None,
            reader_handle: None,
            pending_sms: None,
            routes_catalog: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct PendingSms {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) user: String,
    pub(crate) captcha: String,
    pub(crate) sms_time: u32,
    pub(crate) cookie: Option<String>,
}

pub struct Engine {
    pub(crate) data_dir: PathBuf,
    pub(crate) vpn: Arc<dyn VpnControl>,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) sink: Arc<dyn EventSink>,
    pub(crate) inner: Mutex<Inner>,
    pub(crate) captcha: Mutex<Option<oneshot::Sender<String>>>,
    pub(crate) sms: Mutex<Option<oneshot::Sender<String>>>,
    pub(crate) route_conflict: Mutex<Option<oneshot::Sender<bool>>>,
    pub(crate) login_err_num: Mutex<HashMap<String, u32>>,
    pub(crate) connecting: AtomicBool,
    pub(crate) reconnecting: AtomicBool,
    pub(crate) closed_generation: AtomicU64,
    pub(crate) uplink_drops: AtomicU64,
    pub(crate) packets_in: AtomicU64,
    pub(crate) packets_out: AtomicU64,
    pub(crate) dropped_out: AtomicU64,
    pub(crate) health_tcp_in: AtomicU64,
    pub(crate) health_icmp_in: AtomicU64,
    pub(crate) health_dns_in: AtomicU64,
    pub(crate) probe_failures: AtomicU32,
    pub(crate) health_recovery: Mutex<HealthRecoveryState>,
    pub(crate) health_notice_at: Mutex<Option<Instant>>,
}

#[derive(Default)]
pub(crate) struct HealthRecoveryState {
    pub(crate) last_at: Option<Instant>,
    pub(crate) window_start: Option<Instant>,
    pub(crate) count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecoveryGate {
    Allowed,
    Cooling,
    Exhausted,
}

pub(crate) struct BusyGuard<'a>(pub(crate) &'a AtomicBool);

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub(crate) struct ReconnectGuard<'a>(pub(crate) &'a AtomicBool);

impl Drop for ReconnectGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub(crate) enum ReopenError {
    Retry(String),
    Fatal(String),
    SessionExpired(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VerifyOutcome {
    Recovered,
    NoTraffic,
    Failed,
}

impl Engine {
    pub fn new(
        data_dir: PathBuf,
        vpn: Arc<dyn VpnControl>,
        secrets: Arc<dyn SecretStore>,
        sink: Arc<dyn EventSink>,
    ) -> Arc<Self> {
        Arc::new(Self {
            data_dir,
            vpn,
            secrets,
            sink,
            inner: Mutex::new(Inner::new()),
            captcha: Mutex::new(None),
            sms: Mutex::new(None),
            route_conflict: Mutex::new(None),
            login_err_num: Mutex::new(HashMap::new()),
            connecting: AtomicBool::new(false),
            reconnecting: AtomicBool::new(false),
            closed_generation: AtomicU64::new(0),
            uplink_drops: AtomicU64::new(0),
            packets_in: AtomicU64::new(0),
            packets_out: AtomicU64::new(0),
            dropped_out: AtomicU64::new(0),
            health_tcp_in: AtomicU64::new(0),
            health_icmp_in: AtomicU64::new(0),
            health_dns_in: AtomicU64::new(0),
            probe_failures: AtomicU32::new(0),
            health_recovery: Mutex::new(HealthRecoveryState::default()),
            health_notice_at: Mutex::new(None),
        })
    }

    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn captcha_lock(&self) -> std::sync::MutexGuard<'_, Option<oneshot::Sender<String>>> {
        self.captcha.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn sms_lock(&self) -> std::sync::MutexGuard<'_, Option<oneshot::Sender<String>>> {
        self.sms.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn route_conflict_lock(&self) -> std::sync::MutexGuard<'_, Option<oneshot::Sender<bool>>> {
        self.route_conflict
            .lock()
            .unwrap_or_else(|err| err.into_inner())
    }

    fn remembered_login_err_num(&self, host: &str, port: u16, user: &str) -> u32 {
        self.login_err_num
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .get(&helpers::login_err_key(host, port, user))
            .copied()
            .unwrap_or(0)
    }

    fn remember_login_err_num(&self, host: &str, port: u16, user: &str, count: u32) {
        let key = helpers::login_err_key(host, port, user);
        let mut map = self
            .login_err_num
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        if count == 0 {
            map.remove(&key);
        } else {
            map.insert(key, count);
        }
    }

    pub(crate) fn emit(&self, event: EngineEvent) {
        self.sink.emit(&event);
    }

    pub(crate) fn set_phase(&self, phase: Phase, detail: impl Into<String>) {
        let detail = detail.into();
        {
            let mut inner = self.lock();
            inner.phase = phase;
            inner.detail = detail.clone();
        }
        let abnormal = self.lock().abnormal_disconnect;
        self.emit(EngineEvent::State {
            state: phase.key().to_string(),
            label: phase.label().to_string(),
            detail,
            abnormal,
        });
    }

    pub(crate) fn log(&self, message: impl Into<String>) {
        let line = format!(
            "[{}] {}",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            message.into()
        );
        self.emit(EngineEvent::Log { line: line.clone() });
        self.write_log_file(&line);
    }

    /// 供 FFI / 原生壳记录与连接流程相关的附加信息
    pub fn report_log(&self, message: impl Into<String>) {
        self.log(message);
    }

    fn write_log_file(&self, line: &str) {
        use std::io::Write;

        let dir = self.data_dir.join("logs");
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let path = dir.join("client.log");
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.len() > 2 * 1024 * 1024 {
                let _ = std::fs::rename(&path, dir.join("client.old.log"));
            }
        }
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = writeln!(file, "{line}");
        }
    }

    pub fn phase(&self) -> (String, String) {
        let inner = self.lock();
        (inner.phase.key().to_string(), inner.detail.clone())
    }

    pub fn is_connected(&self) -> bool {
        self.lock().phase.connected()
    }

    pub fn is_busy(&self) -> bool {
        self.connecting.load(Ordering::SeqCst) || self.reconnecting.load(Ordering::SeqCst)
    }

    /// 网关下发的完整路由目录；第二个返回值表示当前是否存在已登录会话
    pub fn route_catalog(&self) -> (Vec<RouteEntry>, bool) {
        let inner = self.lock();
        let online = inner.phase == Phase::Connected || inner.session.is_some();
        (inner.routes_catalog.clone(), online)
    }

    pub fn session_summary(&self) -> Option<SessionSummary> {
        let inner = self.lock();
        inner.session.as_ref().map(helpers::summary)
    }

    pub fn snapshot(&self) -> StatsDto {
        let inner = self.lock();
        let stats = inner.tunnel.as_ref().map(|t| t.stats()).unwrap_or_default();
        StatsDto {
            vip: inner
                .session
                .as_ref()
                .map(|s| s.vip.clone())
                .unwrap_or_default(),
            routes: inner.session.as_ref().map(|s| s.routes.len()).unwrap_or(0),
            duration_secs: inner.started_at.map(|t| t.elapsed().as_secs()).unwrap_or(0),
            bytes_up: stats.bytes_up,
            bytes_down: stats.bytes_down,
            packets_up: stats.packets_up,
            packets_down: stats.packets_down,
            packets_in: self.packets_in.load(Ordering::Relaxed),
            packets_out: self.packets_out.load(Ordering::Relaxed),
            dropped_out: self.dropped_out.load(Ordering::Relaxed),
        }
    }

    pub(crate) fn note_uplink_packet(&self, packet: &[u8]) {
        match helpers::ipv4_protocol(packet) {
            Some(6) => {
                self.health_tcp_in.fetch_add(1, Ordering::Relaxed);
            }
            Some(1) => {
                self.health_icmp_in.fetch_add(1, Ordering::Relaxed);
            }
            Some(17) if crate::protocol::ipv4_udp_dst_port(packet) == Some(53) => {
                self.health_dns_in.fetch_add(1, Ordering::Relaxed);
            }
            _ => {}
        }
    }

    pub(crate) fn note_uplink_drop(&self) {
        let drops = self.uplink_drops.fetch_add(1, Ordering::Relaxed) + 1;
        if drops == 1 || drops.is_multiple_of(100) {
            self.log(format!("隧道上行队列已满或已关闭，累计丢弃 {drops} 个报文"));
        }
    }

    pub(crate) fn health_sample(&self) -> Option<HealthSample> {
        let inner = self.lock();
        let tunnel = inner.tunnel.as_ref()?;
        inner.tun.as_ref()?;
        let stats = tunnel.stats();
        Some(HealthSample {
            generation: inner.tun_generation,
            packets_in: self.packets_in.load(Ordering::Relaxed),
            packets_up: stats.packets_up,
            packets_down: stats.packets_down,
            packets_out: self.packets_out.load(Ordering::Relaxed),
            dropped_out: self.dropped_out.load(Ordering::Relaxed),
            uplink_drops: self.uplink_drops.load(Ordering::Relaxed),
            tcp_in: self.health_tcp_in.load(Ordering::Relaxed),
            icmp_in: self.health_icmp_in.load(Ordering::Relaxed),
            udp_dns_in: self.health_dns_in.load(Ordering::Relaxed),
            probe_failures: self.probe_failures.load(Ordering::Relaxed),
        })
    }

    pub(crate) fn begin_health_recovery(&self) -> RecoveryGate {
        let mut state = self
            .health_recovery
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let now = Instant::now();
        if let Some(window_start) = state.window_start {
            if now.duration_since(window_start) > HEALTH_RECOVERY_WINDOW {
                state.window_start = Some(now);
                state.count = 0;
            }
        } else {
            state.window_start = Some(now);
        }
        if let Some(last_at) = state.last_at {
            if now.duration_since(last_at) < HEALTH_RECOVERY_COOLDOWN {
                return RecoveryGate::Cooling;
            }
        }
        if state.count >= HEALTH_RECOVERY_LIMIT {
            return RecoveryGate::Exhausted;
        }
        state.count += 1;
        state.last_at = Some(now);
        RecoveryGate::Allowed
    }

    pub(crate) fn health_notice_due(&self) -> bool {
        let mut last = self
            .health_notice_at
            .lock()
            .unwrap_or_else(|err| err.into_inner());
        let now = Instant::now();
        if let Some(at) = *last {
            if now.duration_since(at) < HEALTH_RECOVERY_COOLDOWN {
                return false;
            }
        }
        *last = Some(now);
        true
    }

    pub(crate) fn reset_health_state(&self) {
        *self
            .health_recovery
            .lock()
            .unwrap_or_else(|err| err.into_inner()) = HealthRecoveryState::default();
        *self
            .health_notice_at
            .lock()
            .unwrap_or_else(|err| err.into_inner()) = None;
        self.health_tcp_in.store(0, Ordering::Relaxed);
        self.health_icmp_in.store(0, Ordering::Relaxed);
        self.health_dns_in.store(0, Ordering::Relaxed);
        self.probe_failures.store(0, Ordering::Relaxed);
    }

    pub(crate) fn note_probe_success(&self) {
        let previous = self.probe_failures.swap(0, Ordering::Relaxed);
        if previous >= crate::session::health::PROBE_FAIL_THRESHOLD {
            self.log(format!("DNS 探活已恢复（此前连续失败 {previous} 次）"));
        }
    }

    pub(crate) fn note_probe_failure(&self) {
        let count = self
            .probe_failures
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1);
        if count == crate::session::health::PROBE_FAIL_THRESHOLD {
            self.log(format!("DNS 探活连续失败 {count} 次，隧道下行可能已中断"));
        } else if count > crate::session::health::PROBE_FAIL_THRESHOLD && count.is_multiple_of(10) {
            self.log(format!("DNS 探活连续失败 {count} 次"));
        }
    }

    pub(crate) fn on_health_issue(self: &Arc<Self>, issue: HealthIssue) {
        if self.reconnecting.swap(true, Ordering::SeqCst) {
            return;
        }
        let engine = self.clone();
        tokio::spawn(async move {
            let _guard = ReconnectGuard(&engine.reconnecting);
            engine.recover_data_plane(issue).await;
        });
    }

    pub fn submit_captcha(&self, code: String) -> bool {
        let code = code.trim().to_string();
        if code.is_empty() {
            return false;
        }
        match self.captcha_lock().take() {
            Some(tx) => tx.send(code).is_ok(),
            None => false,
        }
    }

    pub fn submit_sms(&self, code: String) -> bool {
        let code = code.trim().to_string();
        if code.is_empty() {
            return false;
        }
        match self.sms_lock().take() {
            Some(tx) => tx.send(code).is_ok(),
            None => false,
        }
    }

    pub fn submit_route_conflict(&self, accept: bool) -> bool {
        match self.route_conflict_lock().take() {
            Some(tx) => tx.send(accept).is_ok(),
            None => false,
        }
    }

    /// 重新发送动态验证码，返回网关给出的有效期（秒）
    pub async fn resend_sms(&self) -> Result<u32, String> {
        let pending = { self.lock().pending_sms.clone() };
        let Some(pending) = pending else {
            return Err("当前没有等待中的动态验证码".into());
        };

        let mut auth = AuthClient::new(
            pending.host.clone(),
            pending.port,
            pending.user.clone(),
            String::new(),
        );
        if let Some(cookie) = &pending.cookie {
            auth.set_cookie(cookie.clone());
        }
        let result = auth
            .send_sms(&pending.user, &pending.captcha)
            .await
            .map_err(|err| err.user_message())?;
        if let Some(current) = self.lock().pending_sms.as_mut() {
            current.sms_time = result.sms_time;
            current.cookie = auth.cookie().map(str::to_string);
        }
        self.log(format!(
            "动态验证码已重新发送，有效期 {} 秒",
            result.valid_time
        ));
        Ok(result.valid_time)
    }

    /// 已连接状态下修改密码，复用登录会话 Cookie
    pub async fn change_password(
        self: &Arc<Self>,
        old_password: String,
        new_password: String,
    ) -> Result<(), String> {
        if old_password.is_empty() {
            return Err("请输入原密码".into());
        }
        if new_password.is_empty() {
            return Err("请输入新密码".into());
        }
        let (gateway, port, user, session_id, cookie) = {
            let inner = self.lock();
            let session = inner
                .session
                .as_ref()
                .ok_or_else(|| "请先连接网关后再修改密码".to_string())?;
            let user = if inner.login_user.is_empty() {
                session.user_name.clone()
            } else {
                inner.login_user.clone()
            };
            (
                session.gateway.clone(),
                session.port,
                user,
                session.session_id.clone(),
                inner.session_cookie.clone(),
            )
        };
        if user.is_empty() {
            return Err("无法确定当前登录账号".into());
        }
        let Some(cookie) = cookie else {
            return Err("登录会话已失效，请重新连接后再修改密码".into());
        };

        let mut auth = AuthClient::new(gateway.clone(), port, String::new(), String::new());
        auth.set_cookie(cookie);
        auth.change_password(&user, &old_password, &new_password, &session_id)
            .await
            .map_err(|err| err.user_message())?;
        password_reset::clear(&self.data_dir, &gateway, port, &user);
        self.secrets.delete_password(&user);
        self.log("密码修改成功，登录会话将注销");
        self.disconnect().await
    }

    pub(crate) async fn refresh_expired_password(
        &self,
        host: &str,
        port: u16,
        user: &str,
        password: &str,
    ) -> bool {
        let mut auth = AuthClient::new(host, port, String::new(), String::new());
        match auth.change_password(user, password, password, "").await {
            Ok(()) => true,
            Err(err) => {
                self.log(format!("密码有效期自动刷新失败：{}", err.user_message()));
                false
            }
        }
    }

    pub(crate) async fn wait_sms(&self) -> Result<String, String> {
        let (tx, rx) = oneshot::channel();
        *self.sms_lock() = Some(tx);
        let cancel = { self.lock().cancel.clone() };
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = self.sms_lock().take();
                Err("连接已取消".to_string())
            }
            result = tokio::time::timeout(SMS_TIMEOUT, rx) => match result {
                Ok(Ok(code)) => Ok(code),
                Ok(Err(_)) => Err("动态验证码输入已取消".to_string()),
                Err(_) => {
                    let _ = self.sms_lock().take();
                    Err(format!("动态验证码输入超时（{} 秒）", SMS_TIMEOUT.as_secs()))
                }
            }
        }
    }

    pub(crate) async fn wait_captcha(&self) -> Result<String, String> {
        let (tx, rx) = oneshot::channel();
        *self.captcha_lock() = Some(tx);
        let cancel = { self.lock().cancel.clone() };
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = self.captcha_lock().take();
                Err("连接已取消".to_string())
            }
            result = tokio::time::timeout(CAPTCHA_TIMEOUT, rx) => match result {
                Ok(Ok(code)) => Ok(code),
                Ok(Err(_)) => Err("验证码输入已取消".to_string()),
                Err(_) => {
                    let _ = self.captcha_lock().take();
                    Err(format!("验证码输入超时（{} 秒）", CAPTCHA_TIMEOUT.as_secs()))
                }
            }
        }
    }

    /// 密码校验通过后，等待并提交短信或企业微信动态验证码，最多重试 3 次
    pub(crate) async fn complete_sms_login(
        self: &Arc<Self>,
        auth: &mut AuthClient,
        form: &LoginForm,
        captcha: &str,
        sms_time: u32,
        mut challenge: bool,
    ) -> Result<LoginSession, String> {
        {
            let cookie = auth.cookie().map(|value| {
                let value = value.to_string();
                if value.contains("sv_un=") {
                    value
                } else {
                    format!("{value}; sv_un={}", form.user)
                }
            });
            let mut inner = self.lock();
            inner.pending_sms = Some(PendingSms {
                host: form.gateway.clone(),
                port: form.port_or_default(),
                user: form.user.clone(),
                captcha: captcha.to_string(),
                sms_time,
                cookie,
            });
        }

        let mut attempt = 0u32;
        let mut kick_attempted = false;
        let mut notice: Option<String> = None;
        loop {
            attempt += 1;
            self.set_phase(
                Phase::SmsPending,
                notice.clone().unwrap_or_else(|| {
                    if challenge {
                        "请输入动态口令".to_string()
                    } else {
                        "请输入动态验证码".to_string()
                    }
                }),
            );
            self.emit(EngineEvent::SmsChallenge {
                challenge,
                message: notice.clone(),
            });

            let code = match self.wait_sms().await {
                Ok(code) => code,
                Err(err) => {
                    self.lock().pending_sms = None;
                    return Err(err);
                }
            };

            let cookie = {
                let inner = self.lock();
                inner
                    .pending_sms
                    .as_ref()
                    .and_then(|pending| pending.cookie.clone())
            };
            if let Some(cookie) = cookie {
                auth.set_cookie(cookie);
            }
            match auth.login_by_sms(&form.user, &code).await {
                Ok(session) => {
                    self.lock().pending_sms = None;
                    return Ok(session);
                }
                Err(AuthError::Rejected { code: -40045, .. }) if attempt < 3 => {
                    self.log("动态验证码错误或已过期，请重新输入");
                    notice = Some("验证码错误或已过期，请重新输入".into());
                    continue;
                }
                Err(AuthError::NeedSms { .. }) if attempt < 3 => {
                    self.log("动态验证码错误，请重新输入");
                    notice = Some("验证码错误或已过期，请重新输入".into());
                    continue;
                }
                Err(AuthError::Rejected { code: -40077, .. }) if !kick_attempted => {
                    kick_attempted = true;
                    self.log("账号已在别处登录，正在踢出旧会话并继续登录");
                    match auth.kick_user().await {
                        Ok(session) => {
                            self.lock().pending_sms = None;
                            return Ok(session);
                        }
                        Err(AuthError::NeedSms {
                            challenge: next_challenge,
                            sms_time,
                        }) => {
                            challenge = next_challenge;
                            let cookie = auth.cookie().map(str::to_string);
                            if let Some(pending) = self.lock().pending_sms.as_mut() {
                                pending.sms_time = sms_time;
                                if cookie.is_some() {
                                    pending.cookie = cookie;
                                }
                            }
                            notice = Some("验证码已失效，请重新输入".into());
                            continue;
                        }
                        Err(AuthError::PasswordChangeRequired { code, user }) => {
                            let message = password_change_message(code);
                            let user = if user.trim().is_empty() {
                                form.user.clone()
                            } else {
                                user
                            };
                            self.emit(EngineEvent::PasswordChangeRequired {
                                code,
                                user,
                                host: form.gateway.clone(),
                                port: form.port_or_default(),
                                message: message.clone(),
                            });
                            self.lock().pending_sms = None;
                            return Err(message);
                        }
                        Err(err) => {
                            self.lock().pending_sms = None;
                            return Err(err.user_message());
                        }
                    }
                }
                Err(err) => {
                    self.lock().pending_sms = None;
                    return Err(err.user_message());
                }
            }
        }
    }
}

impl Engine {
    /// 读取当前设置并构造原生壳建立 VPN 所需配置
    pub(crate) fn build_vpn_config(&self, session: &LoginSession) -> VpnConfig {
        VpnConfig {
            gateway: session.gateway.clone(),
            gateway_ip: session.gateway_ip.clone(),
            vip: session.vip.clone(),
            vip_mask: session.vip_mask.clone(),
            dns1: session.dns1.clone(),
            dns2: session.dns2.clone(),
            mtu: 1400,
            routes: session
                .routes
                .iter()
                .map(|route| VpnRoute {
                    dest: route.dest.clone(),
                    mask: route.mask.clone(),
                    prefix: route.prefix,
                })
                .collect(),
        }
    }

    /// 读取当前设置中的自动重连策略
    pub(crate) fn auto_reconnect_policy(&self) -> (bool, u32) {
        let settings = settings::load(&self.data_dir);
        (
            settings.auto_reconnect,
            settings.auto_reconnect_max_attempts,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{MemorySecretStore, VpnConfig, VpnStartFuture, VpnStopFuture};

    struct RecordingSink {
        events: Mutex<Vec<EngineEvent>>,
    }

    impl EventSink for RecordingSink {
        fn emit(&self, event: &EngineEvent) {
            self.events
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .push(event.clone());
        }
    }

    struct UnusedVpn;

    impl VpnControl for UnusedVpn {
        fn start<'a>(&'a self, _config: VpnConfig) -> VpnStartFuture<'a> {
            Box::pin(async { Err("测试环境不应启动 VPN".to_string()) })
        }

        fn stop<'a>(&'a self) -> VpnStopFuture<'a> {
            Box::pin(async {})
        }
    }

    fn test_engine(name: &str) -> (Arc<Engine>, Arc<RecordingSink>) {
        let dir =
            std::env::temp_dir().join(format!("topsap-core-engine-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sink = Arc::new(RecordingSink {
            events: Mutex::new(Vec::new()),
        });
        let engine = Engine::new(
            dir,
            Arc::new(UnusedVpn),
            Arc::new(MemorySecretStore::new()),
            sink.clone(),
        );
        (engine, sink)
    }

    #[test]
    fn 初始状态与断开幂等() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (engine, _sink) = test_engine("idle");
        assert_eq!(engine.phase().0, "idle");
        assert!(!engine.is_connected());
        assert!(runtime.block_on(engine.disconnect()).is_ok());
        assert!(engine.session_summary().is_none());
        let stats = engine.snapshot();
        assert_eq!(stats.vip, "");
        assert_eq!(stats.routes, 0);
        assert!(!engine.submit_captcha("   ".into()));
        assert!(!engine.submit_sms(String::new()));
    }

    #[test]
    fn 非法登录表单不启动连接流程() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (engine, _sink) = test_engine("invalid-form");
        let form = LoginForm {
            gateway: " ".into(),
            port: None,
            user: "u".into(),
            password: "p".into(),
            remember: false,
            lines: vec![],
            connect_type: 0,
            connect_timeout: 3,
        };
        assert!(runtime.block_on(engine.connect(form)).is_err());
        assert_eq!(engine.phase().0, "idle");
    }
}

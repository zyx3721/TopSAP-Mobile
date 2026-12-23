//! 连接建立、隧道数据面、断开清理与自动重连。

use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use base64::Engine as _;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::auth::error::password_change_message;
use crate::auth::{AuthClient, AuthError, LoginSession};
use crate::domain::dto::{EngineEvent, LoginForm};
use crate::engine::helpers::{
    self, build_candidates, cached_gateway_ip, probe_name, reconnect_delay,
};
use crate::engine::{
    BusyGuard, Engine, ReconnectGuard, ReopenError, VerifyOutcome, GATEWAY_RESOLVE_TIMEOUT,
    HEALTH_FAIL_MESSAGE, HEALTH_RECONNECT_MAX, HEALTH_VERIFY_TIMEOUT, PROBE_BIND_RETRIES,
    PROBE_BIND_RETRY_DELAY, PROBE_INTERVAL,
};
use crate::platform::TunIo;
use crate::session::health::{HealthIssue, HealthTracker};
use crate::session::probe::DnsProbe;
use crate::session::state::Phase;
use crate::tunnel::{TunnelEvent, TunnelHandle};
use crate::{password_reset, route_policy, settings, tls, tunnel};

impl Engine {
    pub async fn connect(
        self: &Arc<Self>,
        form: LoginForm,
    ) -> Result<crate::domain::dto::SessionSummary, String> {
        let form = form.normalized()?;
        if self.connecting.swap(true, Ordering::SeqCst) {
            return Err("已有连接操作正在进行，请稍候".into());
        }
        let _busy = BusyGuard(&self.connecting);

        if self.is_connected() {
            self.disconnect().await?;
        }

        self.set_phase(Phase::Probing, "正在探测网关");
        let cancel = {
            let mut inner = self.lock();
            inner.cancel = CancellationToken::new();
            inner.user_disconnect = false;
            inner.abnormal_disconnect = false;
            inner.cancel.clone()
        };
        let candidates = build_candidates(&form);
        let (gateway, port, param, auth_cookie) = match helpers::select_line(
            &candidates,
            form.connect_type,
            form.connect_timeout,
        )
        .await
        {
            Ok(result) => result,
            Err(err) => {
                self.log(format!("网关探测失败：{err}"));
                self.set_phase(Phase::Failed, err.clone());
                return Err(err);
            }
        };
        if candidates.len() > 1 {
            self.log(format!(
                "已选择线路 {gateway}:{port}（共 {} 条候选，模式 {}）",
                candidates.len(),
                form.connect_type
            ));
        }

        let has_reset_marker = password_reset::recent(&self.data_dir, &gateway, port, &form.user)
            || candidates.iter().any(|(host, candidate_port)| {
                password_reset::recent(&self.data_dir, host, *candidate_port, &form.user)
            });
        if !form.password.is_empty()
            && has_reset_marker
            && self
                .refresh_expired_password(&gateway, port, &form.user, &form.password)
                .await
        {
            password_reset::clear(&self.data_dir, &gateway, port, &form.user);
            for (host, candidate_port) in &candidates {
                password_reset::clear(&self.data_dir, host, *candidate_port, &form.user);
            }
            self.log("检测到近期重置密码，已刷新密码有效期");
        }

        let mut auth = AuthClient::new(
            gateway.clone(),
            port,
            form.user.clone(),
            form.password.clone(),
        );
        if !auth_cookie.is_empty() {
            auth.set_cookie(auth_cookie);
        }
        let remembered_err_num = self.remembered_login_err_num(&gateway, port, &form.user);
        if remembered_err_num > 0 {
            auth.set_login_err_num(remembered_err_num);
        }
        let mut captcha_required = param.captcha_required(remembered_err_num);
        self.log(format!(
            "网关能力探测完成（{}，验证码{}）",
            if param.vpn_version.is_empty() {
                "版本未知"
            } else {
                &param.vpn_version
            },
            if captcha_required {
                "必需"
            } else if param.captcha_auto() {
                "按失败次数"
            } else {
                "非必需"
            }
        ));

        let mut captcha_prompts = 0u32;
        let mut session = loop {
            let code = if captcha_required {
                self.set_phase(
                    Phase::CaptchaPending,
                    if captcha_prompts == 0 {
                        "正在获取验证码"
                    } else {
                        "正在刷新验证码"
                    },
                );
                let png = match auth.captcha().await {
                    Ok(png) => png,
                    Err(err) => {
                        let message = err.user_message();
                        self.log(format!("获取验证码失败：{message}"));
                        self.set_phase(Phase::Failed, message.clone());
                        return Err(message);
                    }
                };
                self.emit(EngineEvent::Captcha {
                    png_base64: base64::engine::general_purpose::STANDARD.encode(&png),
                });
                self.set_phase(Phase::CaptchaPending, "等待输入验证码");
                self.wait_captcha().await?
            } else {
                String::new()
            };

            if cancel.is_cancelled() {
                return Err("连接已取消".into());
            }

            self.set_phase(Phase::Authenticating, "正在校验账号");
            match auth.submit(&code).await {
                Ok(session) => break session,
                Err(AuthError::Rejected { code: ret, .. })
                    if captcha_required
                        && matches!(ret, -40135 | -40018)
                        && captcha_prompts < 4 =>
                {
                    captcha_prompts += 1;
                    self.log(format!("验证码校验失败（Ret={ret}），已自动刷新验证码"));
                    continue;
                }
                Err(AuthError::Rejected { .. })
                    if !captcha_required
                        && param.captcha_auto()
                        && auth.login_err_num() >= crate::auth::model::AUTO_CAPTCHA_THRESHOLD
                        && captcha_prompts < 3 =>
                {
                    captcha_prompts += 1;
                    captcha_required = true;
                    self.remember_login_err_num(&gateway, port, &form.user, auth.login_err_num());
                    self.log("登录失败次数已达到网关上限，接下来需要输入图形验证码");
                    continue;
                }
                Err(AuthError::Rejected { code: -40077, .. }) => {
                    self.log("账号已在别处登录，正在踢出旧会话并继续登录");
                    match auth.kick_user().await {
                        Ok(session) => break session,
                        Err(AuthError::NeedSms {
                            challenge,
                            sms_time,
                        }) => {
                            self.log("踢出旧会话后需要重新输入动态验证码");
                            match self
                                .complete_sms_login(&mut auth, &form, &code, sms_time, challenge)
                                .await
                            {
                                Ok(session) => break session,
                                Err(message) => {
                                    self.log(format!("动态验证码登录失败：{message}"));
                                    self.set_phase(Phase::Failed, message.clone());
                                    return Err(message);
                                }
                            }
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
                                host: gateway.clone(),
                                port,
                                message: message.clone(),
                            });
                            self.log(format!("登录失败：{message}"));
                            self.set_phase(Phase::Failed, message.clone());
                            return Err(message);
                        }
                        Err(err) => {
                            let message = err.user_message();
                            self.log(format!("踢出旧会话失败：{message}"));
                            self.set_phase(Phase::Failed, message.clone());
                            return Err(message);
                        }
                    }
                }
                Err(AuthError::NeedSms {
                    challenge,
                    sms_time,
                }) => {
                    self.log(if challenge {
                        "网关要求输入动态口令"
                    } else {
                        "网关要求输入动态验证码（已发送至绑定的手机或企业微信）"
                    });
                    match self
                        .complete_sms_login(&mut auth, &form, &code, sms_time, challenge)
                        .await
                    {
                        Ok(session) => break session,
                        Err(message) => {
                            self.log(format!("动态验证码登录失败：{message}"));
                            self.set_phase(Phase::Failed, message.clone());
                            return Err(message);
                        }
                    }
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
                        host: gateway.clone(),
                        port,
                        message: message.clone(),
                    });
                    self.log(format!("登录失败：{message}"));
                    self.set_phase(Phase::Failed, message.clone());
                    return Err(message);
                }
                Err(err) => {
                    let message = err.user_message();
                    self.remember_login_err_num(&gateway, port, &form.user, auth.login_err_num());
                    self.log(format!("登录失败：{message}"));
                    self.set_phase(Phase::Failed, message.clone());
                    return Err(message);
                }
            }
        };
        self.remember_login_err_num(&gateway, port, &form.user, 0);
        let session_cookie = auth.cookie().map(str::to_string);
        password_reset::clear(&self.data_dir, &gateway, port, &form.user);
        if session.gateway_version.is_empty() {
            session.gateway_version = param.vpn_version.clone();
        }
        session.gateway = gateway.clone();
        session.port = port;
        if let Ok(ip) = tls::resolve_ip(&gateway).await {
            session.gateway_ip = Some(ip.to_string());
        }

        let display_user = if session.user_name.is_empty() {
            form.user.clone()
        } else {
            session.user_name.clone()
        };
        self.log(format!(
            "登录成功：{display_user}，虚拟 IP {}，下发路由 {} 条",
            session.vip,
            session.routes.len()
        ));

        let disabled_routes = settings::load(&self.data_dir).disabled_routes;
        route_policy::save_cache(&self.data_dir, &session.routes);
        let routes_catalog = session.routes.clone();
        if !disabled_routes.is_empty() {
            let total = session.routes.len();
            session.routes = route_policy::filter_routes(&session.routes, &disabled_routes);
            let skipped = total - session.routes.len();
            if skipped > 0 {
                self.log(format!(
                    "已按设置排除 {skipped} 条隧道路由（网关下发 {total} 条）"
                ));
            }
        }

        {
            let mut inner = self.lock();
            inner.session = Some(session.clone());
            inner.routes_catalog = routes_catalog;
            inner.session_cookie = session_cookie;
            inner.login_user = form.user.clone();
        }

        if let Err(err) = self.establish(&session, &cancel).await {
            let mut cleanup = AuthClient::new_with_timeout(
                session.gateway.clone(),
                session.port,
                String::new(),
                String::new(),
                Duration::from_secs(2),
            );
            let _ = cleanup.logout(&session.session_id).await;
            {
                let mut inner = self.lock();
                inner.session = None;
                inner.session_cookie = None;
                inner.login_user.clear();
                inner.tun = None;
                inner.tunnel = None;
                inner.started_at = None;
            }
            self.log(format!("连接失败：{err}"));
            self.set_phase(Phase::Failed, err.clone());
            return Err(err);
        }

        let summary = helpers::summary(&session);
        let mut current = settings::load(&self.data_dir);
        current.gateway = summary.gateway.clone();
        current.port = summary.port;
        current.user = form.user.clone();
        current.remember = form.remember;
        if let Err(err) = settings::save(&self.data_dir, &current) {
            self.report_log(format!("保存设置失败：{err}"));
        }
        if form.remember {
            if let Err(err) = self.secrets.save_password(&form.user, &form.password) {
                self.report_log(format!("记住密码失败：{err}"));
            }
        } else {
            self.secrets.delete_password(&form.user);
        }
        Ok(summary)
    }

    pub(crate) async fn establish(
        self: &Arc<Self>,
        session: &LoginSession,
        cancel: &CancellationToken,
    ) -> Result<(), String> {
        self.reset_health_state();
        self.packets_in.store(0, Ordering::Relaxed);
        self.packets_out.store(0, Ordering::Relaxed);
        self.dropped_out.store(0, Ordering::Relaxed);
        self.uplink_drops.store(0, Ordering::Relaxed);

        self.set_phase(Phase::CreatingTun, "正在准备系统 VPN");
        let config = self.build_vpn_config(session);
        let tun = match self.vpn.start(config).await {
            Ok(tun) => tun,
            Err(err) => {
                self.log(format!("启动系统 VPN 失败：{err}"));
                return Err(err);
            }
        };
        if cancel.is_cancelled() {
            let _ = self.vpn.stop().await;
            return Err("连接已取消".into());
        }
        self.log(format!("系统 VPN 已就绪：{}", tun.name()));

        self.set_phase(Phase::Handshaking, "正在建立隧道");
        let (event_tx, event_rx) = mpsc::channel::<TunnelEvent>(tunnel::EVENT_QUEUE);
        let tunnel = match tunnel::open(session, event_tx, cancel.clone()).await {
            Ok(tunnel) => tunnel,
            Err(err) => {
                let _ = self.vpn.stop().await;
                return Err(err.to_string());
            }
        };
        self.log_handshake_mismatch(session, &tunnel);
        self.log("隧道 TLS 已建立");

        let reader_stop = Arc::new(AtomicBool::new(true));
        let (up_tx, up_rx) = mpsc::channel::<Vec<u8>>(1024);
        let reader_tun = tun.clone();
        let stop = reader_stop.clone();
        let reader = std::thread::spawn(move || {
            while stop.load(Ordering::Relaxed) {
                if !reader_tun.wait_readable(200) {
                    continue;
                }
                while let Some(packet) = reader_tun.recv_packet() {
                    if up_tx.blocking_send(packet).is_err() {
                        return;
                    }
                }
            }
        });
        let uplink_task = spawn_uplink(up_rx, Arc::downgrade(self), cancel.clone());
        let generation = {
            let mut inner = self.lock();
            inner.tun_generation = inner.tun_generation.wrapping_add(1);
            inner.tun_generation
        };
        let tunnel_task =
            spawn_tunnel_events(event_rx, tun.clone(), Arc::downgrade(self), generation);
        let stats_task = spawn_stats(Arc::downgrade(self), cancel.clone());
        let health_task = spawn_health(Arc::downgrade(self), cancel.clone());
        let probe_task = spawn_session_probe(Arc::downgrade(self), cancel.clone(), session);
        let mut tasks = vec![uplink_task, stats_task, health_task];
        if let Some(task) = probe_task {
            tasks.push(task);
        }

        {
            let mut inner = self.lock();
            inner.tun = Some(tun);
            inner.tunnel = Some(tunnel);
            inner.tunnel_task = Some(tunnel_task);
            inner.tasks = tasks;
            inner.reader_stop = Some(reader_stop);
            inner.reader_handle = Some(reader);
            inner.started_at = Some(Instant::now());
        }

        self.set_phase(
            Phase::Configuring,
            format!("已配置 {} 条分流路由", session.routes.len()),
        );
        self.log(format!(
            "系统 VPN 分流路由 {} 条，DNS {}，MTU 1400",
            session.routes.len(),
            if session.dns2.is_empty() {
                session.dns1.clone()
            } else {
                format!("{} / {}", session.dns1, session.dns2)
            }
        ));
        self.set_phase(Phase::Connected, "");
        if self.closed_generation.load(Ordering::SeqCst) == generation {
            self.on_tunnel_closed("连接建立后立即断开".into(), generation);
        }
        if session.account_end_days > 0 || session.password_remind_days > 0 {
            self.emit(EngineEvent::ExpiryReminder {
                account_end: session.account_end_days,
                password_remind: session.password_remind_days,
            });
        }
        Ok(())
    }

    pub async fn disconnect(self: &Arc<Self>) -> Result<(), String> {
        let active = {
            let inner = self.lock();
            inner.phase != Phase::Idle
                || inner.tunnel.is_some()
                || inner.tun.is_some()
                || inner.session.is_some()
        };
        if !active {
            return Ok(());
        }
        self.set_phase(Phase::Disconnecting, "正在断开");
        let cleanup_ok = self.teardown().await;
        self.set_phase(Phase::Idle, "");
        if cleanup_ok {
            self.log("已断开并释放系统 VPN");
        } else {
            self.log("已断开（部分资源清理失败，详见上方日志）");
        }
        Ok(())
    }

    pub(crate) async fn teardown(self: &Arc<Self>) -> bool {
        let (tunnel, tun, tunnel_task, tasks, reader_stop, reader, session) = {
            let mut inner = self.lock();
            inner.user_disconnect = true;
            inner.cancel.cancel();
            inner.pending_sms = None;
            (
                inner.tunnel.take(),
                inner.tun.take(),
                inner.tunnel_task.take(),
                std::mem::take(&mut inner.tasks),
                inner.reader_stop.take(),
                inner.reader_handle.take(),
                inner.session.clone(),
            )
        };

        let _ = self.sms_lock().take();
        let _ = self.captcha_lock().take();
        let _ = self.route_conflict_lock().take();

        if let Some(tunnel) = &tunnel {
            tunnel.close();
        }
        if let Some(task) = tunnel_task {
            task.abort();
            let _ = task.await;
        }
        for task in tasks {
            task.abort();
            let _ = task.await;
        }
        if let Some(stop) = reader_stop {
            stop.store(false, Ordering::Relaxed);
        }
        if let Some(handle) = reader {
            let _ = tokio::task::spawn_blocking(move || {
                let _ = handle.join();
            })
            .await;
        }
        drop(tun);
        self.vpn.stop().await;

        let logout_ok = if let Some(session) = session {
            if session.session_id.trim().is_empty() {
                true
            } else {
                let mut auth = AuthClient::new(
                    session.gateway.clone(),
                    session.port,
                    String::new(),
                    String::new(),
                );
                match auth.logout(&session.session_id).await {
                    Ok(()) => true,
                    Err(_) => {
                        self.log("注销会话失败，单点登录名额可能需要等待超时释放");
                        false
                    }
                }
            }
        } else {
            true
        };

        {
            let mut inner = self.lock();
            inner.tun = None;
            inner.started_at = None;
            inner.session = None;
            inner.session_cookie = None;
            inner.login_user.clear();
        }
        drop(tunnel);
        logout_ok
    }

    fn on_tunnel_closed(self: &Arc<Self>, reason: String, generation: u64) {
        let engine = self.clone();
        tokio::spawn(async move { engine.handle_tunnel_closed(reason, generation).await });
    }

    async fn on_gateway_rejected(self: &Arc<Self>, reason: String) {
        self.log(reason.clone());
        let _ = self.teardown().await;
        self.lock().abnormal_disconnect = true;
        self.set_phase(Phase::Failed, reason);
    }

    async fn on_session_expired(self: &Arc<Self>, reason: String) {
        self.log(format!("登录会话已失效（可能被后台强制注销）：{reason}"));
        let _ = self.teardown().await;
        self.log("已释放系统 VPN，请重新登录");
        self.lock().abnormal_disconnect = true;
        self.set_phase(Phase::Failed, "登录会话已过期，请重新登录");
        self.emit(EngineEvent::Error {
            message: "登录会话已过期，请重新登录".into(),
        });
    }

    fn log_handshake_mismatch(&self, session: &LoginSession, tunnel: &TunnelHandle) {
        let Some(info) = tunnel.handshake() else {
            return;
        };
        if let Some(vip) = info.vip {
            if vip.to_string() != session.vip {
                self.log(format!(
                    "警告：隧道侧虚拟 IP {vip} 与登录响应 {} 不一致，仍按登录响应配置",
                    session.vip
                ));
            }
        }
        if let Some(mask) = info.mask {
            if mask.to_string() != session.vip_mask {
                self.log(format!(
                    "警告：隧道侧掩码 {mask} 与登录响应 {} 不一致",
                    session.vip_mask
                ));
            }
        }
    }

    async fn handle_tunnel_closed(self: Arc<Self>, reason: String, generation: u64) {
        {
            let inner = self.lock();
            if generation != inner.tun_generation {
                return;
            }
        }
        self.closed_generation.store(generation, Ordering::SeqCst);

        if self.reconnecting.swap(true, Ordering::SeqCst) {
            return;
        }
        let _guard = ReconnectGuard(&self.reconnecting);

        let (auto_reconnect, max_attempts) = self.auto_reconnect_policy();
        let should_reconnect = {
            let inner = self.lock();
            inner.phase == Phase::Connected && !inner.user_disconnect
        };
        if !should_reconnect {
            return;
        }
        if !auto_reconnect {
            self.lock().abnormal_disconnect = true;
            self.log(format!("隧道已断开：{reason}，自动重连已关闭"));
            let _ = self.disconnect().await;
            return;
        }

        self.log(format!("隧道已断开：{reason}"));
        self.set_phase(Phase::Reconnecting, "正在重连");

        let cancel = { self.lock().cancel.clone() };
        let mut attempt = 0u32;
        loop {
            attempt += 1;
            if max_attempts > 0 && attempt > max_attempts {
                break;
            }
            let wait = reconnect_delay(attempt);
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = cancel.cancelled() => return,
            }
            if cancel.is_cancelled() {
                return;
            }

            let session = { self.lock().session.clone() };
            let Some(session) = session else { return };
            if max_attempts == 0 {
                self.log(format!(
                    "第 {attempt} 次重连尝试（不限次数，间隔 {} 秒）",
                    wait.as_secs()
                ));
            } else {
                self.log(format!(
                    "第 {attempt}/{max_attempts} 次重连尝试（间隔 {} 秒）",
                    wait.as_secs()
                ));
            }

            match self.reopen_tunnel(&session, &cancel).await {
                Ok(generation) => {
                    match self
                        .verify_data_plane(generation, HEALTH_VERIFY_TIMEOUT)
                        .await
                    {
                        VerifyOutcome::Recovered => {
                            self.log("隧道已恢复");
                            return;
                        }
                        VerifyOutcome::NoTraffic => {
                            self.log("新隧道已建立，暂无流量可验证数据面");
                            return;
                        }
                        VerifyOutcome::Failed => {
                            self.log("新隧道已建立，但数据面未恢复");
                            self.set_phase(Phase::Reconnecting, "数据面未恢复，继续重试");
                        }
                    }
                }
                Err(ReopenError::Retry(err)) => self.log(format!("重连失败：{err}")),
                Err(ReopenError::SessionExpired(err)) => {
                    self.on_session_expired(err).await;
                    return;
                }
                Err(ReopenError::Fatal(err)) => {
                    self.on_gateway_rejected(err).await;
                    return;
                }
            }
        }

        self.lock().abnormal_disconnect = true;
        if max_attempts == 0 {
            self.log("重连已停止，已断开连接");
        } else {
            self.log("重连次数已用尽，已断开连接");
        }
        let _ = self.disconnect().await;
    }

    async fn verify_data_plane(
        self: &Arc<Self>,
        generation: u64,
        timeout: Duration,
    ) -> VerifyOutcome {
        let Some(baseline) = self.health_sample() else {
            return VerifyOutcome::Failed;
        };
        if baseline.generation != generation {
            return VerifyOutcome::Failed;
        }
        let started = Instant::now();
        let mut saw_uplink = false;
        loop {
            if started.elapsed() >= timeout {
                return if saw_uplink {
                    VerifyOutcome::Failed
                } else {
                    VerifyOutcome::NoTraffic
                };
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            if self.lock().cancel.is_cancelled() {
                return VerifyOutcome::Failed;
            }
            let Some(sample) = self.health_sample() else {
                return VerifyOutcome::Failed;
            };
            if sample.generation != generation {
                return VerifyOutcome::Failed;
            }
            if sample.packets_down > baseline.packets_down {
                return VerifyOutcome::Recovered;
            }
            if sample.packets_in > baseline.packets_in {
                saw_uplink = true;
            }
        }
    }

    pub(crate) async fn recover_data_plane(self: &Arc<Self>, issue: HealthIssue) {
        if !self.is_connected() {
            return;
        }
        if let Some(sample) = self.health_sample() {
            self.log(format!(
                "数据面计数：TUN 收 {} / 发 {}，隧道上行 {} / 下行 {}，上行丢弃 {}，TCP/ICMP 上行 {}/{}",
                sample.packets_in,
                sample.packets_out,
                sample.packets_up,
                sample.packets_down,
                sample.uplink_drops,
                sample.tcp_in,
                sample.icmp_in
            ));
        }

        let (auto_reconnect, _) = self.auto_reconnect_policy();
        if !auto_reconnect {
            if self.health_notice_due() {
                self.log(format!(
                    "检测到数据面异常（{}），自动重连已关闭",
                    issue.describe()
                ));
                self.set_phase(Phase::Connected, "数据面异常，请断开重连");
            }
            return;
        }

        match self.begin_health_recovery() {
            crate::engine::RecoveryGate::Allowed => {}
            crate::engine::RecoveryGate::Cooling => {
                self.log("数据面异常仍在恢复冷却期，暂不重复重连");
                return;
            }
            crate::engine::RecoveryGate::Exhausted => {
                self.log(format!(
                    "数据面异常反复出现，已停止自动恢复：{HEALTH_FAIL_MESSAGE}"
                ));
                self.fail_data_plane().await;
                return;
            }
        }

        self.log(format!(
            "检测到数据面异常：{}，开始恢复隧道",
            issue.describe()
        ));
        self.set_phase(Phase::Reconnecting, "数据面异常，正在恢复");

        let cancel = { self.lock().cancel.clone() };
        for attempt in 1..=HEALTH_RECONNECT_MAX {
            if cancel.is_cancelled() {
                return;
            }
            let wait = Duration::from_secs(1u64 << (attempt - 1));
            tokio::time::sleep(wait).await;
            if cancel.is_cancelled() {
                return;
            }
            let session = { self.lock().session.clone() };
            let Some(session) = session else { return };
            self.log(format!(
                "数据面恢复第 {attempt}/{HEALTH_RECONNECT_MAX} 次尝试"
            ));
            match self.reopen_tunnel(&session, &cancel).await {
                Ok(generation) => {
                    match self
                        .verify_data_plane(generation, HEALTH_VERIFY_TIMEOUT)
                        .await
                    {
                        VerifyOutcome::Recovered => {
                            self.log("数据面已恢复");
                            self.set_phase(Phase::Connected, "");
                            return;
                        }
                        VerifyOutcome::NoTraffic => {
                            self.log("新隧道已建立，暂无流量可验证数据面");
                            self.set_phase(Phase::Connected, "");
                            return;
                        }
                        VerifyOutcome::Failed => {
                            self.log("新隧道已建立，但数据面未恢复");
                            self.set_phase(Phase::Reconnecting, "数据面未恢复，继续重试");
                        }
                    }
                }
                Err(ReopenError::Retry(err)) => self.log(format!("数据面恢复失败：{err}")),
                Err(ReopenError::SessionExpired(err)) => {
                    self.on_session_expired(err).await;
                    return;
                }
                Err(ReopenError::Fatal(err)) => {
                    self.on_gateway_rejected(err).await;
                    return;
                }
            }
        }
        self.log(format!("数据面恢复失败：{HEALTH_FAIL_MESSAGE}"));
        self.fail_data_plane().await;
    }

    async fn fail_data_plane(self: &Arc<Self>) {
        let _ = self.teardown().await;
        self.lock().abnormal_disconnect = true;
        self.set_phase(Phase::Failed, HEALTH_FAIL_MESSAGE.to_string());
        self.emit(EngineEvent::Error {
            message: HEALTH_FAIL_MESSAGE.to_string(),
        });
    }

    async fn reconnect_gateway_ip(&self, session: &LoginSession) -> Result<IpAddr, String> {
        if let Some(ip) = cached_gateway_ip(session) {
            return Ok(ip);
        }
        tls::resolve_ip_with_timeout(&session.gateway, GATEWAY_RESOLVE_TIMEOUT)
            .await
            .map_err(|err| err.user_message())
    }

    async fn reopen_tunnel(
        self: &Arc<Self>,
        session: &LoginSession,
        cancel: &CancellationToken,
    ) -> Result<u64, ReopenError> {
        let gateway_ip = self
            .reconnect_gateway_ip(session)
            .await
            .map_err(ReopenError::Retry)?;
        let mut opened = self.open_tunnel_at(session, cancel, gateway_ip).await;
        if let Err(tunnel::TunnelError::Rejected(message)) = &opened {
            return Err(ReopenError::Fatal(message.clone()));
        }
        if opened.is_err() {
            if let Ok(resolved) =
                tls::resolve_ip_with_timeout(&session.gateway, GATEWAY_RESOLVE_TIMEOUT).await
            {
                if resolved != gateway_ip {
                    {
                        let mut inner = self.lock();
                        if let Some(current) = inner.session.as_mut() {
                            current.gateway_ip = Some(resolved.to_string());
                        }
                    }
                    opened = self.open_tunnel_at(session, cancel, resolved).await;
                    if let Err(tunnel::TunnelError::Rejected(message)) = &opened {
                        return Err(ReopenError::Fatal(message.clone()));
                    }
                }
            }
        }
        let (tunnel, event_rx) = opened.map_err(|err| match err {
            tunnel::TunnelError::Rejected(message) => ReopenError::Fatal(message),
            tunnel::TunnelError::SessionExpired(message) => ReopenError::SessionExpired(message),
            other => ReopenError::Retry(other.to_string()),
        })?;
        self.log_handshake_mismatch(session, &tunnel);

        let tun = { self.lock().tun.clone() };
        let Some(tun) = tun else {
            return Err(ReopenError::Retry("系统 VPN 已释放".into()));
        };
        let generation = {
            let mut inner = self.lock();
            inner.tun_generation = inner.tun_generation.wrapping_add(1);
            inner.tun_generation
        };
        let task = spawn_tunnel_events(event_rx, tun, Arc::downgrade(self), generation);
        let old = {
            let mut inner = self.lock();
            let old_tunnel = inner.tunnel.replace(tunnel);
            if let Some(old_task) = inner.tunnel_task.replace(task) {
                old_task.abort();
            }
            old_tunnel
        };
        if let Some(old) = old {
            old.close();
        }

        tokio::time::sleep(Duration::from_millis(300)).await;
        if cancel.is_cancelled() {
            return Err(ReopenError::Retry("连接已取消".into()));
        }
        if self.closed_generation.load(Ordering::SeqCst) == generation {
            return Err(ReopenError::Retry("新隧道建立后立即断开".into()));
        }
        self.set_phase(Phase::Connected, "");
        self.uplink_drops.store(0, Ordering::Relaxed);
        self.probe_failures.store(0, Ordering::Relaxed);
        if self.closed_generation.load(Ordering::SeqCst) == generation {
            self.set_phase(Phase::Reconnecting, "正在重连");
            return Err(ReopenError::Retry("新隧道建立后立即断开".into()));
        }
        Ok(generation)
    }

    async fn open_tunnel_at(
        &self,
        session: &LoginSession,
        cancel: &CancellationToken,
        ip: IpAddr,
    ) -> Result<(TunnelHandle, mpsc::Receiver<TunnelEvent>), tunnel::TunnelError> {
        let (event_tx, event_rx) = mpsc::channel::<TunnelEvent>(tunnel::EVENT_QUEUE);
        let tunnel = tunnel::open_at(session, event_tx, cancel.clone(), ip).await?;
        Ok((tunnel, event_rx))
    }
}

fn spawn_tunnel_events(
    mut event_rx: mpsc::Receiver<TunnelEvent>,
    tun: Arc<dyn TunIo>,
    engine: Weak<Engine>,
    generation: u64,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut non_ipv4 = 0u64;
        while let Some(event) = event_rx.recv().await {
            match event {
                TunnelEvent::Data(packet) => {
                    let ok = tun.send_packet(&packet);
                    if let Some(engine) = engine.upgrade() {
                        if ok {
                            engine.packets_out.fetch_add(1, Ordering::Relaxed);
                        } else {
                            engine.dropped_out.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
                TunnelEvent::NonIpv4Data { len } => {
                    non_ipv4 += 1;
                    if non_ipv4 == 1 || non_ipv4.is_multiple_of(100) {
                        if let Some(engine) = engine.upgrade() {
                            engine.log(format!(
                                "下行数据帧不是 IPv4（len={len}），已丢弃，累计 {non_ipv4} 个"
                            ));
                        }
                    }
                }
                TunnelEvent::Control { msg_type, payload } => {
                    if let Some(engine) = engine.upgrade() {
                        engine.log(format!("控制帧 type={msg_type} len={}", payload.len()));
                    }
                }
                TunnelEvent::Closed { reason } => {
                    if let Some(engine) = engine.upgrade() {
                        engine.on_tunnel_closed(reason, generation);
                    }
                    return;
                }
                TunnelEvent::Rejected {
                    reason,
                    session_expired,
                } => {
                    if let Some(engine) = engine.upgrade() {
                        if session_expired {
                            tokio::spawn(async move { engine.on_session_expired(reason).await });
                        } else {
                            tokio::spawn(async move { engine.on_gateway_rejected(reason).await });
                        }
                    }
                    return;
                }
                TunnelEvent::Ready => {}
            }
        }
    })
}

fn spawn_uplink(
    mut up_rx: mpsc::Receiver<Vec<u8>>,
    engine: Weak<Engine>,
    cancel: CancellationToken,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = cancel.cancelled() => return,
                packet = up_rx.recv() => {
                    let Some(packet) = packet else { return };
                    let Some(engine) = engine.upgrade() else { return };
                    engine.packets_in.fetch_add(1, Ordering::Relaxed);
                    engine.note_uplink_packet(&packet);
                    let tunnel = { engine.lock().tunnel.clone() };
                    if let Some(tunnel) = tunnel {
                        if !tunnel.send_packet(packet) {
                            engine.note_uplink_drop();
                        }
                    }
                }
            }
        }
    })
}

fn spawn_stats(engine: Weak<Engine>, cancel: CancellationToken) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_secs(1)) => {
                    let Some(engine) = engine.upgrade() else { return };
                    let stats = engine.snapshot();
                    engine.emit(EngineEvent::Stats { stats });
                }
            }
        }
    })
}

fn spawn_health(engine: Weak<Engine>, cancel: CancellationToken) -> JoinHandle<()> {
    tokio::spawn(async move {
        let started = Instant::now();
        let mut tracker = HealthTracker::new();
        loop {
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_secs(1)) => {
                    let Some(engine) = engine.upgrade() else { return };
                    if engine.lock().phase != Phase::Connected {
                        continue;
                    }
                    let Some(sample) = engine.health_sample() else { continue };
                    if let Some(issue) = tracker.observe(started.elapsed(), sample) {
                        engine.on_health_issue(issue);
                    }
                }
            }
        }
    })
}

fn spawn_session_probe(
    engine: Weak<Engine>,
    cancel: CancellationToken,
    session: &LoginSession,
) -> Option<JoinHandle<()>> {
    let local = session.vip.parse::<IpAddr>().ok()?;
    if local.is_unspecified() {
        return None;
    }
    let server = [session.dns1.as_str(), session.dns2.as_str()]
        .into_iter()
        .filter_map(|text| text.parse::<IpAddr>().ok())
        .find(|ip| helpers::route_covers_ip(&session.routes, *ip))?;
    Some(spawn_dns_probe(
        engine,
        cancel,
        local,
        std::net::SocketAddr::new(server, 53),
        probe_name(session),
    ))
}

fn spawn_dns_probe(
    engine: Weak<Engine>,
    cancel: CancellationToken,
    local: IpAddr,
    server: std::net::SocketAddr,
    name: String,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut bound = None;
        for attempt in 1..=PROBE_BIND_RETRIES {
            match DnsProbe::bind(local, server, name.clone()).await {
                Ok(probe) => {
                    bound = Some(probe);
                    break;
                }
                Err(_) if attempt < PROBE_BIND_RETRIES => {
                    tokio::time::sleep(PROBE_BIND_RETRY_DELAY).await;
                    if cancel.is_cancelled() {
                        return;
                    }
                }
                Err(err) => {
                    if let Some(engine) = engine.upgrade() {
                        engine.log(format!(
                            "DNS 探活不可用（连续 {PROBE_BIND_RETRIES} 次绑定虚拟 IP 失败）：{err}，已跳过主动探活"
                        ));
                    }
                    return;
                }
            }
        }
        let Some(mut probe) = bound else { return };
        loop {
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = tokio::time::sleep(PROBE_INTERVAL) => {
                    let Some(engine) = engine.upgrade() else { return };
                    if engine.lock().phase != Phase::Connected {
                        continue;
                    }
                    if probe.query().await {
                        engine.note_probe_success();
                    } else {
                        engine.note_probe_failure();
                    }
                }
            }
        }
    })
}

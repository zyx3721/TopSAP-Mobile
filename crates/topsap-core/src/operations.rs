//! 不依赖已连接会话的辅助操作：验证码、找回密码与登录前改密。

use std::path::Path;

use base64::Engine as _;

use crate::auth::AuthClient;
use crate::domain::dto::{CaptchaDto, ForgetPasswordResult};
use crate::password_reset;
use crate::platform::SecretStore;

/// 获取图形验证码（登录页与忘记密码共用），返回 PNG Base64 与绑定 Cookie
pub async fn fetch_captcha(gateway: &str, port: u16) -> Result<CaptchaDto, String> {
    let gateway = gateway.trim().to_string();
    if gateway.is_empty() {
        return Err("请先填写网关地址".into());
    }
    let mut auth = AuthClient::new(gateway, port, String::new(), String::new());
    let png = auth.captcha().await.map_err(|err| err.user_message())?;
    Ok(CaptchaDto {
        png_base64: base64::engine::general_purpose::STANDARD.encode(&png),
        cookie: auth.cookie().unwrap_or_default().to_string(),
    })
}

/// 忘记密码第一步：提交用户名与图形验证码
pub async fn forget_password(
    gateway: &str,
    port: u16,
    user: &str,
    code: &str,
    cookie: &str,
) -> Result<ForgetPasswordResult, String> {
    let gateway = gateway.trim().to_string();
    if gateway.is_empty() {
        return Err("请先填写网关地址".into());
    }
    let user = user.trim();
    if user.is_empty() {
        return Err("请输入用户名".into());
    }
    let code = code.trim();
    if code.is_empty() {
        return Err("请输入图形验证码".into());
    }
    let mut auth = AuthClient::new(gateway, port, String::new(), String::new());
    if !cookie.is_empty() {
        auth.set_cookie(cookie);
    }
    let result = auth
        .forget_password(user, code)
        .await
        .map_err(|err| err.user_message())?;
    Ok(ForgetPasswordResult {
        target: result.target,
        need_sms: result.need_sms,
        cookie: result.cookie,
    })
}

/// 忘记密码第二步：动态验证码与新密码
#[allow(clippy::too_many_arguments)]
pub async fn reset_password(
    data_dir: &Path,
    secrets: &dyn SecretStore,
    gateway: &str,
    port: u16,
    user: &str,
    sms: &str,
    new_password: &str,
    cookie: &str,
) -> Result<ForgetPasswordResult, String> {
    let gateway = gateway.trim().to_string();
    if gateway.is_empty() {
        return Err("请先填写网关地址".into());
    }
    let user = user.trim();
    if user.is_empty() {
        return Err("请输入用户名".into());
    }
    let sms = sms.trim();
    if sms.is_empty() {
        return Err("请输入动态验证码".into());
    }
    if new_password.is_empty() {
        return Err("请输入新密码".into());
    }
    let mut auth = AuthClient::new(gateway.clone(), port, String::new(), String::new());
    if !cookie.is_empty() {
        auth.set_cookie(cookie);
    }
    let result = auth
        .reset_password(user, sms, new_password)
        .await
        .map_err(|err| err.user_message())?;
    let _ = password_reset::mark(data_dir, &gateway, port, user);
    secrets.delete_password(user);
    Ok(ForgetPasswordResult {
        target: result.target,
        need_sms: result.need_sms,
        cookie: result.cookie,
    })
}

/// 未登录状态下修改密码（密码到期、首次登录或管理员要求改密）
pub async fn change_password_for_login(
    data_dir: &Path,
    secrets: &dyn SecretStore,
    gateway: &str,
    port: u16,
    user: &str,
    old_password: &str,
    new_password: &str,
) -> Result<(), String> {
    let gateway = gateway.trim().to_string();
    let user = user.trim();
    if gateway.is_empty() {
        return Err("请先填写网关地址".into());
    }
    if user.is_empty() {
        return Err("请输入用户名".into());
    }
    if old_password.is_empty() {
        return Err("请输入原密码".into());
    }
    if new_password.is_empty() {
        return Err("请输入新密码".into());
    }
    let mut auth = AuthClient::new(gateway.clone(), port, String::new(), String::new());
    auth.change_password(user, old_password, new_password, "")
        .await
        .map_err(|err| err.user_message())?;
    password_reset::clear(data_dir, &gateway, port, user);
    secrets.delete_password(user);
    Ok(())
}

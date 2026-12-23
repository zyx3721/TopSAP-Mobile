//! JSON 命令分发：将共享 UI 的命令映射到核心引擎与领域模块。

use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};

use topsap_core::domain::dto::{AppInfo, AppSettings, ForgetPasswordResult, LoginForm};
use topsap_core::engine::probe_lines;
use topsap_core::profiles::{self, ConnectionProfile};
use topsap_core::{operations, route_policy, settings};

use crate::CoreHandle;

#[derive(Deserialize)]
struct ConnectArgs {
    form: LoginForm,
}

#[derive(Deserialize)]
struct CodeArgs {
    code: String,
}

#[derive(Deserialize)]
struct AcceptArgs {
    accept: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChangePasswordArgs {
    old_password: String,
    new_password: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChangePasswordForLoginArgs {
    gateway: String,
    port: u16,
    user: String,
    old_password: String,
    new_password: String,
}

#[derive(Deserialize)]
struct FetchCaptchaArgs {
    gateway: String,
    port: u16,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ForgetPasswordArgs {
    gateway: String,
    port: u16,
    user: String,
    code: String,
    cookie: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResetPasswordArgs {
    gateway: String,
    port: u16,
    user: String,
    sms: String,
    new_password: String,
    cookie: String,
}

#[derive(Deserialize)]
struct ProbeLinesArgs {
    lines: Vec<String>,
    timeout: u32,
}

#[derive(Deserialize)]
struct NameArgs {
    name: String,
}

#[derive(Deserialize)]
struct ProfileArgs {
    profile: ConnectionProfile,
}

#[derive(Deserialize)]
struct SettingsArgs {
    settings: AppSettings,
}

#[derive(Deserialize)]
struct PathArgs {
    path: String,
}

#[derive(Deserialize)]
struct UserArgs {
    user: String,
}

fn parse<T: DeserializeOwned>(args: &Value) -> Result<T, String> {
    serde_json::from_value(args.clone()).map_err(|err| format!("参数错误：{err}"))
}

fn to_json<T: serde::Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|err| format!("序列化响应失败：{err}"))
}

impl CoreHandle {
    pub(crate) async fn dispatch(&self, command: &str, args_json: &str) -> Result<Value, String> {
        let args: Value = if args_json.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(args_json).map_err(|err| format!("参数格式错误：{err}"))?
        };

        match command {
            "app_info" => to_json(AppInfo {
                version: topsap_core::VERSION.to_string(),
                platform: std::env::consts::OS.to_string(),
                arch: std::env::consts::ARCH.to_string(),
                elevated: false,
            }),
            "connect" => {
                let args: ConnectArgs = parse(&args)?;
                let summary = self.engine.connect(args.form).await?;
                to_json(summary)
            }
            "disconnect" => {
                self.engine.disconnect().await?;
                Ok(Value::Null)
            }
            "engine_snapshot" => to_json(self.engine.snapshot()),
            "session_summary" => match self.engine.session_summary() {
                Some(summary) => to_json(summary),
                None => Ok(Value::Null),
            },
            "submit_captcha" => {
                let args: CodeArgs = parse(&args)?;
                Ok(json!(self.engine.submit_captcha(args.code)))
            }
            "submit_sms" => {
                let args: CodeArgs = parse(&args)?;
                Ok(json!(self.engine.submit_sms(args.code)))
            }
            "submit_route_conflict" => {
                let args: AcceptArgs = parse(&args)?;
                Ok(json!(self.engine.submit_route_conflict(args.accept)))
            }
            "resend_sms" => Ok(json!(self.engine.resend_sms().await?)),
            "change_password" => {
                let args: ChangePasswordArgs = parse(&args)?;
                self.engine
                    .change_password(args.old_password, args.new_password)
                    .await?;
                Ok(Value::Null)
            }
            "change_password_for_login" => {
                let args: ChangePasswordForLoginArgs = parse(&args)?;
                operations::change_password_for_login(
                    &self.data_dir,
                    &*self.secrets,
                    &args.gateway,
                    args.port,
                    &args.user,
                    &args.old_password,
                    &args.new_password,
                )
                .await?;
                Ok(Value::Null)
            }
            "fetch_captcha" => {
                let args: FetchCaptchaArgs = parse(&args)?;
                let captcha = operations::fetch_captcha(&args.gateway, args.port).await?;
                to_json(captcha)
            }
            "forget_password" => {
                let args: ForgetPasswordArgs = parse(&args)?;
                let result: ForgetPasswordResult = operations::forget_password(
                    &args.gateway,
                    args.port,
                    &args.user,
                    &args.code,
                    &args.cookie,
                )
                .await?;
                to_json(result)
            }
            "reset_password" => {
                let args: ResetPasswordArgs = parse(&args)?;
                let result: ForgetPasswordResult = operations::reset_password(
                    &self.data_dir,
                    &*self.secrets,
                    &args.gateway,
                    args.port,
                    &args.user,
                    &args.sms,
                    &args.new_password,
                    &args.cookie,
                )
                .await?;
                to_json(result)
            }
            "probe_lines" => {
                let args: ProbeLinesArgs = parse(&args)?;
                to_json(probe_lines(args.lines, args.timeout).await)
            }
            "list_connections" => to_json(profiles::load(&self.data_dir)),
            "save_connection" => {
                let args: ProfileArgs = parse(&args)?;
                let saved = profiles::upsert(&self.data_dir, args.profile)?;
                to_json(saved)
            }
            "delete_connection" => {
                let args: NameArgs = parse(&args)?;
                profiles::remove(&self.data_dir, &args.name)?;
                Ok(Value::Null)
            }
            "set_active_connection" => {
                let args: NameArgs = parse(&args)?;
                profiles::set_active(&self.data_dir, &args.name)?;
                Ok(Value::Null)
            }
            "clear_connections" => {
                profiles::clear(&self.data_dir)?;
                Ok(Value::Null)
            }
            "import_connections" => {
                let args: PathArgs = parse(&args)?;
                let count = profiles::import_from_file(&self.data_dir, &PathBuf::from(args.path))?;
                Ok(json!(count))
            }
            "export_connections" => {
                let args: PathArgs = parse(&args)?;
                let count = profiles::export_to_file(&self.data_dir, &PathBuf::from(args.path))?;
                Ok(json!(count))
            }
            "load_settings" => to_json(settings::load(&self.data_dir)),
            "save_settings" => {
                let args: SettingsArgs = parse(&args)?;
                settings::save(&self.data_dir, &args.settings)?;
                Ok(Value::Null)
            }
            "route_policy" => {
                let (catalog, online) = self.engine.route_catalog();
                to_json(route_policy::snapshot(&self.data_dir, &catalog, online))
            }
            "open_log_dir" => {
                let dir = self.data_dir.join("logs");
                let _ = std::fs::create_dir_all(&dir);
                Ok(json!(dir.to_string_lossy().to_string()))
            }
            "load_password" => {
                let args: UserArgs = parse(&args)?;
                use topsap_core::platform::SecretStore as _;
                Ok(json!(self.secrets.load_password(&args.user)))
            }
            "has_saved_password" => {
                let args: UserArgs = parse(&args)?;
                use topsap_core::platform::SecretStore as _;
                Ok(json!(self.secrets.load_password(&args.user).is_some()))
            }
            "delete_password" => {
                let args: UserArgs = parse(&args)?;
                use topsap_core::platform::SecretStore as _;
                self.secrets.delete_password(&args.user);
                Ok(Value::Null)
            }
            other => Err(format!("未知命令：{other}")),
        }
    }
}

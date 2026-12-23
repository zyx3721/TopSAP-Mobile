//! TopSAP Mobile 共享核心：协议、认证、TLS 隧道、会话引擎与领域逻辑。
//!
//! 本 crate 不依赖 Tauri 或任何桌面系统接口；系统 VPN 与凭据存储通过
//! `topsap-platform` trait 注入。

pub mod auth;
pub mod domain;
pub mod engine;
pub mod operations;
pub mod password_reset;
pub mod profiles;
pub mod protocol;
pub mod route_policy;
pub mod session;
pub mod settings;
pub mod tls;
pub mod tunnel;

pub use topsap_platform as platform;

/// 移动端核心版本号，与 Cargo 包版本保持一致
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
